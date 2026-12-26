//! What a client does with running sessions.

use std::sync::Arc;

use tokio::sync::mpsc;
use tokio_util::task::TaskTracker;
use uuid::Uuid;

use super::connection::ConnectionError;
use crate::engine::Engine;
use crate::engine::sessions::{Client, Desk};
use crate::protocol::{ToEngine, ToUi};

/// Closes all sessions for the client when it goes.
pub struct Looking {
    engine: Engine,
    client: Client,
}

impl Looking {
    /// What the client has to hear comes to the desk.
    pub fn new(engine: Engine, id: Uuid, desk: Desk) -> Self {
        let colors = Arc::default();
        Self {
            engine,
            client: Client { id, desk, colors },
        }
    }

    /// Every message gets what it asked for or an answer that says why not. The
    /// connection stays.
    pub async fn take(
        &mut self,
        message: ToEngine,
        answers: &mpsc::Sender<ToUi>,
        starting: &TaskTracker,
    ) -> Result<(), ConnectionError> {
        let terminals = self.engine.terminals();
        let client = &self.client;
        let (session, result) = match message {
            ToEngine::StartShell { ask, folder, size } => {
                let answer = answers.clone().try_reserve_owned();
                let answer = answer.map_err(|_| ConnectionError::TooSlow)?;
                let (engine, colors) = (self.engine.clone(), (*client.colors).clone());
                starting.spawn(async move {
                    let session = engine.start_shell(folder, size, colors).await;
                    answer.send(ToUi::Started { ask, session });
                });
                return Ok(());
            }
            ToEngine::Agent {
                ask,
                account,
                request,
                size,
            } => {
                let answer = answers.clone().try_reserve_owned();
                let answer = answer.map_err(|_| ConnectionError::TooSlow)?;
                let screen = (size, (*client.colors).clone());
                let engine = self.engine.clone();
                starting.spawn(async move {
                    let told = engine.agent(account, *request, screen).await;
                    let told = Box::new(told);
                    answer.send(ToUi::Agent { ask, answer: told });
                });
                return Ok(());
            }
            ToEngine::Colors(colors) => {
                self.client.colors = Arc::new(colors);
                terminals.set_colors(&self.client);
                return Ok(());
            }
            ToEngine::StopSession { session } => (session, terminals.stop(session)),
            ToEngine::Open { session, size } => {
                (session, terminals.open(session, client.clone(), size))
            }
            ToEngine::Close { session } => (session, terminals.close(session, client)),
            ToEngine::Input { session, input } => {
                (session, terminals.input(session, client, input).await)
            }
            ToEngine::Resize { session, size } => {
                (session, terminals.resize(session, client, size))
            }
            ToEngine::History {
                session,
                before,
                count,
            } => (
                session,
                terminals.history(session, client, before, count).await,
            ),
            ToEngine::ResetTerminal { session } => {
                (session, terminals.reset(session, client).await)
            }
            _ => return Err(ConnectionError::Unexpected),
        };
        if let Err(why) = result {
            client.desk.refuse(session, why);
        }
        Ok(())
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.engine.terminals().close_all(&self.client);
    }
}
