//! Keeps the UI and the engine in touch, so that the UI never waits.
//!
//! The UI runs on the main thread and the connection on a thread of its own.
//! Effects of the UI become orders for that thread, and whatever the engine
//! says becomes an [`Input`] of the UI.

use std::io;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tokio::runtime::Builder;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;

use super::app::Effect;
use super::browser::Browser;
use super::client::{Client, ClientError, connect_or_start};
use super::inbox::Sender;
use super::terminal::Input;
use crate::paths::Paths;
use crate::protocol::{ToEngine, ToUi};

/// How long the last orders may take when the UI closes.
const PATIENCE: Duration = Duration::from_secs(1);
/// After this long without a UI, people wonder what is going on.
const NOTICEABLE: Duration = Duration::from_secs(1);
/// The full reason has several lines, which only fit into a shell.
const SEE_WHY: &str = "Could not restart the engine. Quit with :q and start again to see why.";

#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("Could not start: {}. Try again.", .0.kind())]
    Start(io::Error),
    /// The program file is gone, so no engine can be started from it.
    #[error("cruisectl was updated or removed. Close it with :q and start it again.")]
    Replaced,
    #[error(transparent)]
    Client(#[from] ClientError),
}

enum Order {
    Send(ToEngine),
    Restart,
}

/// Says which program to start as the engine. Asked again each time.
type Program = Box<dyn Fn() -> Result<PathBuf, LinkError> + Send>;

/// The way from the UI to the engine.
pub struct Link {
    orders: UnboundedSender<Order>,
    inputs: Sender,
    /// Closed once the thread has ended.
    ended: mpsc::Receiver<()>,
    browser: Browser,
}

impl Link {
    /// Connects to the engine and starts it if needed. From then on, `inputs`
    /// gets everything it says. Blocks, and calls `on_wait` if it takes long.
    pub fn open(
        paths: &Paths,
        demo: bool,
        inputs: Sender,
        on_wait: impl FnOnce(),
    ) -> Result<Self, LinkError> {
        Self::open_with(Box::new(program), paths, demo, inputs, on_wait)
    }

    fn open_with(
        program: Program,
        paths: &Paths,
        demo: bool,
        inputs: Sender,
        on_wait: impl FnOnce(),
    ) -> Result<Self, LinkError> {
        let runtime = Builder::new_current_thread().enable_all().build();
        let runtime = runtime.map_err(LinkError::Start)?;
        let worker = Worker {
            program,
            paths: paths.clone(),
            demo,
            inputs: inputs.clone(),
        };
        let client = runtime.block_on(async {
            let mut connected = pin!(worker.connect());
            match timeout(NOTICEABLE, &mut connected).await {
                Ok(client) => client,
                Err(_) => {
                    on_wait();
                    connected.await
                }
            }
        })?;
        if client.is_new() {
            worker.tell(Input::StartedEngine);
        }
        let (orders, to_do) = unbounded_channel();
        let (end, ended) = mpsc::channel();
        thread::spawn(move || {
            let _end: mpsc::Sender<()> = end;
            runtime.block_on(worker.run(client, to_do));
        });
        Ok(Self {
            orders,
            inputs,
            ended,
            browser: Browser::of_system(|name| std::env::var_os(name)),
        })
    }

    /// Never blocks. A page is opened in a thread of its own, which ends with the
    /// program.
    pub fn on_effect(&self, effect: Effect) {
        let order = match effect {
            Effect::Send(message) => Order::Send(message),
            Effect::RestartEngine => Order::Restart,
            Effect::Browse(address) => return self.browse(address),
            // These are for the terminal and the keeper.
            Effect::Quit
            | Effect::Edit(_)
            | Effect::EditPost(_)
            | Effect::EditText(_)
            | Effect::Copy(_)
            | Effect::KeepPanes(_) => return,
        };
        // The thread only ends early by a panic, which ends the program.
        let _ = self.orders.send(order);
    }

    fn browse(&self, address: String) {
        let (inputs, browser) = (self.inputs.clone(), self.browser.clone());
        thread::spawn(move || {
            if browser.open(&address).is_err() {
                // If the UI has closed, nobody needs to know.
                let _ = inputs.send(Input::NoBrowser(address));
            }
        });
    }

    /// Lets the last orders reach the engine, which keeps running.
    pub fn close(self) {
        drop(self.orders);
        let _ = self.ended.recv_timeout(PATIENCE);
    }
}

struct Worker {
    program: Program,
    paths: Paths,
    demo: bool,
    inputs: Sender,
}

impl Worker {
    async fn connect(&self) -> Result<Client, LinkError> {
        Ok(connect_or_start(&(self.program)()?, &self.paths, self.demo).await?)
    }

    fn tell(&self, input: Input) {
        // If the UI has closed, `orders` ends as well.
        let _ = self.inputs.send(input);
    }

    /// Runs until the UI closes.
    async fn run(self, client: Client, mut orders: UnboundedReceiver<Order>) {
        let mut client = Some(client);
        loop {
            tokio::select! {
                biased;
                order = orders.recv() => match order {
                    Some(Order::Send(message)) => {
                        if let Some(client) = &client {
                            // If the engine is gone, the next message says so.
                            let _ = client.send(message);
                        }
                    }
                    Some(Order::Restart) => tokio::select! {
                        restarted = self.restart(client.take()) => client = restarted,
                        () = closed(&mut orders) => return,
                    },
                    None => break,
                },
                message = next(&mut client) => self.pass_on(message, &mut client),
            }
        }
        if let Some(client) = client {
            client.leave().await;
        }
    }

    fn pass_on(&self, message: Option<ToUi>, client: &mut Option<Client>) {
        match message {
            Some(message) => self.tell(Input::Message(message)),
            None => {
                *client = None;
                self.tell(Input::Disconnected);
            }
        }
    }

    /// Reports a new engine or a failure. If the old one still ran, there is
    /// nothing to say.
    async fn restart(&self, old: Option<Client>) -> Option<Client> {
        match self.replace(old).await {
            Ok(client) => {
                if client.is_new() {
                    self.tell(Input::NewEngine);
                }
                Some(client)
            }
            Err(error) => {
                self.tell(not_restarted(&error));
                None
            }
        }
    }

    async fn replace(&self, old: Option<Client>) -> Result<Client, LinkError> {
        // An engine that nothing can replace had better go on.
        (self.program)()?;
        if let Some(old) = old {
            old.shut_down(&self.paths).await?;
        }
        self.connect().await
    }
}

/// The window has only one line for the reason.
fn not_restarted(error: &LinkError) -> Input {
    match error {
        LinkError::Client(ClientError::StillStarting(_)) => Input::LateEngine,
        LinkError::Client(ClientError::DidNotStart(_)) => Input::NotRestarted(SEE_WHY.into()),
        other => Input::NotRestarted(other.to_string()),
    }
}

/// Never returns without a connection.
async fn next(client: &mut Option<Client>) -> Option<ToUi> {
    match client {
        Some(client) => client.next().await,
        None => std::future::pending().await,
    }
}

/// Returns once the UI has closed. Used only during a restart: until that has
/// ended, the app takes the engine for starting and gives no orders.
async fn closed(orders: &mut UnboundedReceiver<Order>) {
    while orders.recv().await.is_some() {}
}

/// The file of this program. Asked again each time, because an update replaces
/// it while the program runs.
fn program() -> Result<PathBuf, LinkError> {
    let program = std::env::current_exe().map_err(LinkError::Start)?;
    // Linux adds " (deleted)" to the path of a file that is gone.
    if program.exists() {
        Ok(program)
    } else {
        Err(LinkError::Replaced)
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
