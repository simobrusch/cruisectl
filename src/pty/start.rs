//! Puts the parts together.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use pty_process::Command;
use rustix::fs::{Access, access};
use rustix::pty::ptsname;
use tokio::process::Child;
use tokio::runtime::Handle;

use super::child::Running;
use super::crew::{Crew, Send};
use super::environment::{CAREFUL_GIT, Variables, get, keep_path_out_of, passed, proxies};
use super::go_ahead::{GoAhead, NO_LOGIN};
use super::helper::id_of;
use super::leftovers::{self, VARIABLE};
use super::memory::Group;
use super::network::{Internet, Network, Open, Outside, WayOut};
use super::places::{Places, Wanted};
use super::program::{check_interpreter, find};
use super::sandbox::{self, Access as Change, MOST_TIME, Sandbox};
use super::starter::on_lasting_thread;
use super::stop::Session;
use super::{AgentHome, Launch, Limits, Size, StartError};
use crate::family::Process;

/// Everything is decided, and only the start is left.
pub(super) struct Plan {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
    pub variables: Variables,
    /// The variable that marks everything in the sandbox, as `NAME=value`.
    pub mark: Option<OsString>,
    /// Without it, nothing in the sandbox starts.
    pub go_ahead: Option<GoAhead>,
    /// Keeps the way out open, if there is one.
    pub open: Option<Open>,
}

/// `bwrap` is its path, if there is one.
pub(super) fn start_with(launch: Launch, bwrap: Option<&Path>) -> Result<Running, StartError> {
    start_sending(launch, bwrap, Process::send)
}

/// `send` ends the programs of a shell. A test can pretend that it may not.
pub(super) fn start_sending(
    launch: Launch,
    bwrap: Option<&Path>,
    send: Send,
) -> Result<Running, StartError> {
    let runtime = Handle::try_current().map_err(io::Error::other)?;
    let size = launch.size;
    let (is_agent, home) = match &launch.limits {
        Limits::Agent { home, .. } => (true, home.clone()),
        Limits::CleanUpOnly { .. } => (false, None),
    };
    let left_out = if is_agent {
        proxies(&launch.env)
    } else {
        Vec::new()
    };
    let plan = plan(launch, bwrap, &left_out, true, Arc::new(Internet))?;
    // For a moment, our side of the terminal has no mark against being
    // inherited: the library sets it after opening, and takes over a handle of
    // our own only in unsafe code. On this thread no other program starts
    // meanwhile, and a sandbox closes all handles that it doesn't know. But runs
    // of `crate::ai` start theirs on other threads, so one of those could get it.
    let started = on_lasting_thread(move || {
        let _runtime = runtime.enter();
        open(plan, size, left_out, send, home)
    });
    started?.map_err(StartError::from)
}

/// Everything that is `left_out` doesn't reach the program.
pub(super) fn plan(
    launch: Launch,
    bwrap: Option<&Path>,
    left_out: &[String],
    has_terminal: bool,
    outside: Arc<dyn Outside>,
) -> Result<Plan, StartError> {
    let Launch {
        program,
        args,
        folder,
        mut env,
        limits,
        ..
    } = launch;
    let folder = std::path::absolute(&folder)?;
    if !folder.is_dir() || access(&folder, Access::EXEC_OK).is_err() {
        return Err(StartError::NoFolder(folder));
    }
    env.retain(|(name, _)| !left_out.contains(name));
    let is_agent = matches!(limits, Limits::Agent { .. });
    let mut variables = passed(env, is_agent);
    if let Limits::Agent {
        folder,
        git,
        temp,
        home,
        ..
    } = &limits
    {
        let mut written = vec![folder.as_path(), git, temp];
        written.extend(
            home.iter()
                .flat_map(|home| home.written())
                .map(PathBuf::as_path),
        );
        keep_path_out_of(&written, &mut variables);
    }
    let program = find(&program, get(&variables, "PATH"), &folder)?;
    let network = match &limits {
        Limits::Agent { network, .. } => network.clone(),
        Limits::CleanUpOnly { .. } => Network::default(),
    };
    let sandbox = match limits {
        Limits::CleanUpOnly { in_work_folder } => {
            let careful = CAREFUL_GIT.iter().filter(|_| in_work_folder);
            let careful = careful.map(|(name, value)| ((*name).into(), (*value).into()));
            variables.extend(careful);
            None
        }
        Limits::Agent { .. } => {
            let mut sandbox = for_agent(&limits, &folder, bwrap, &mut variables)?;
            if !has_terminal {
                sandbox.without_terminal();
            }
            Some(sandbox)
        }
    };
    let mut plan = Plan {
        program,
        arguments: args,
        folder,
        variables,
        mark: None,
        go_ahead: None,
        open: None,
    };
    match sandbox {
        Some(sandbox) => {
            let way = WayOut::new(network, outside, has_terminal)?;
            plan.enter(sandbox, way, Instant::now() + MOST_TIME)?;
        }
        None => plan.check(&|_| true, false)?,
    }
    Ok(plan)
}

fn for_agent(
    limits: &Limits,
    folder: &Path,
    bwrap: Option<&Path>,
    variables: &mut Variables,
) -> Result<Sandbox, StartError> {
    let Limits::Agent {
        folder: work_folder,
        git,
        may_write,
        covered,
        reads,
        home: agent_home,
        temp,
        network,
    } = limits
    else {
        return Err(StartError::Unsafe("there are none.".into()));
    };
    let bwrap = bwrap.ok_or_else(|| StartError::NoSandbox(sandbox::missing()))?;
    let home = get(variables, "HOME");
    let home = home.ok_or_else(|| StartError::Unsafe("the variable HOME is missing.".into()))?;
    let places = Places::check(Wanted {
        home: Some(home),
        folder: work_folder,
        git: Some(git),
        temp: Some(temp),
        covered,
        reads,
        agent_home: agent_home.as_deref(),
    });
    let places = places.map_err(StartError::Unsafe)?;
    places.make_covered()?;
    let folder = folder.canonicalize()?;
    let mut open = [Some(&places.folder), places.temp.as_ref()]
        .into_iter()
        .flatten();
    if !open.any(|open| folder.starts_with(open)) {
        let text = format!("{} is outside of its work folder.", folder.display());
        return Err(StartError::Unsafe(text));
    }
    let temp = places.temp.as_deref().and_then(Path::to_str);
    variables.push(("TMPDIR".into(), temp.unwrap_or("/tmp").into()));
    // The user may have set the same ones, for their own programs.
    let ours = agent_home.iter().flat_map(|home| home.variables.clone());
    for (name, value) in ours.chain(network.variables()) {
        variables.retain(|(other, _)| *other != name);
        variables.push((name, value));
    }
    let access = if *may_write {
        Change::Write
    } else {
        Change::Read
    };
    let mut sandbox = Sandbox::for_agent(bwrap, &places, access);
    sandbox.go_to(&folder);
    Ok(sandbox)
}

impl Plan {
    /// Puts the group with its limit around all of it.
    pub fn enter_group(&mut self, mut group: Group) {
        group.arguments.push(self.program.clone().into());
        group.arguments.append(&mut self.arguments);
        (self.program, self.arguments) = (group.program, group.arguments);
        self.variables.extend(group.variables);
    }

    /// Puts the sandbox around the program, and tries it out until the deadline.
    pub fn enter(
        &mut self,
        mut sandbox: Sandbox,
        way: Option<(WayOut, Open)>,
        deadline: Instant,
    ) -> Result<(), StartError> {
        self.program = sandbox.show_program(&self.program);
        self.check(&|file| sandbox.sees(file), true)?;
        sandbox.try_out(deadline).map_err(StartError::NoSandbox)?;
        let (way_out, open) = way.unzip();
        if way_out.is_some() {
            let (name, value) = NO_LOGIN;
            self.variables.push((name.into(), value.into()));
        }
        self.open = open;
        let go_ahead = GoAhead::new(way_out)?;
        let (file, mut arguments) = sandbox.command(&go_ahead).map_err(StartError::NoSandbox)?;
        self.go_ahead = Some(go_ahead);
        arguments.push(self.program.clone().into());
        arguments.append(&mut self.arguments);
        (self.program, self.arguments) = (file, arguments);
        // The paths of the sandbox are full ones, and it goes there itself.
        self.folder = "/".into();
        let value = leftovers::mark();
        self.mark = Some([VARIABLE, "=", &value].concat().into());
        self.variables.push((VARIABLE.into(), value));
        Ok(())
    }

    fn check(&self, sees: &dyn Fn(&Path) -> bool, in_sandbox: bool) -> Result<(), StartError> {
        let path = get(&self.variables, "PATH");
        let checked = check_interpreter(&self.program, path, sees);
        checked.map_err(|interpreter| StartError::NoInterpreter {
            program: self.program.clone(),
            interpreter,
            in_sandbox,
        })
    }
}

/// Needs a runtime, and a thread that lives as long as the program.
fn open(
    mut plan: Plan,
    size: Size,
    left_out: Vec<String>,
    send: Send,
    home: Option<Box<AgentHome>>,
) -> io::Result<Running> {
    let (pty, pts) = pty_process::open().map_err(plain)?;
    let name = ptsname(&pty, Vec::new())?.to_string_lossy().into_owned();
    pty.resize(pty_process::Size::new(
        size.rows.max(1),
        size.columns.max(1),
    ))
    .map_err(plain)?;
    let mut command = Command::new(plan.program)
        .args(plan.arguments)
        .current_dir(plan.folder)
        .env_clear()
        .envs(plan.variables)
        // A shell is not killed but hung up, see `Session`.
        .kill_on_drop(plan.mark.is_some());
    let way_out = plan.go_ahead.as_mut().and_then(|all| all.way_out.as_mut());
    if let Some(way_out) = way_out {
        command = command.stdin(way_out.socket()?);
    }
    let child: Child = command.spawn(pts).map_err(plain)?;
    let id = id_of(child.id().unwrap_or_default())?;
    if let Some(go_ahead) = plan.go_ahead {
        go_ahead.give(id)?;
    }
    let is_shell = plan.mark.is_none();
    let crew = match plan.mark {
        Some(mark) => Crew::in_sandbox(id, mark),
        None => Crew::in_terminal(id, name.into(), send),
    };
    let refusals = plan.open.as_ref().map(Open::refusals).unwrap_or_default();
    let session = Session::new(child, crew)?.keep(home, plan.open);
    Running::new(pty, session, is_shell, left_out, refusals)
}

fn plain(error: pty_process::Error) -> io::Error {
    match error {
        pty_process::Error::Io(error) => error,
        pty_process::Error::Rustix(error) => error.into(),
        error => io::Error::other(error.to_string()),
    }
}
