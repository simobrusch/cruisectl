//! Brings the listening sockets out of the sandbox, before anything else starts in
//! there.
//!
//! Only somebody inside can make them, since the sandbox has a network of its own.
//! So this program starts itself in there for a moment. It gets one socket, sends
//! the listening ones through it, and ends. What starts afterwards gets nothing of
//! this.

use std::ffi::OsString;
use std::io::{self, ErrorKind, IoSlice, IoSliceMut, PipeReader, PipeWriter, pipe};
use std::mem::MaybeUninit;
use std::net::{Ipv4Addr, TcpListener};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use tokio::sync::oneshot;

use super::outside::Outside;
use super::proxy::{self, Listeners, Rules};
use super::{Network, PROXY_PORT, Refusals, places};

/// One for the proxy, and one for a port of this computer.
const MOST_SOCKETS: usize = 2;

/// How the sandbox starts this program. It is open there as file 7.
#[cfg(not(test))]
const HELPER: [&str; 2] = ["/proc/self/fd/7", "open-network"];
/// The program with the tests plays it.
#[cfg(test)]
const HELPER: [&str; 6] = [
    "/usr/bin/env",
    // Nothing can be written there.
    "LLVM_PROFILE_FILE=/dev/null",
    "/proc/self/fd/7",
    "--ignored",
    "--exact",
    "pty::network::tests::sandbox::plays_the_helper",
];

/// Everything that is needed until the program starts.
pub(in crate::pty) struct WayOut {
    rules: Rules,
    ours: UnixStream,
    theirs: Option<OwnedFd>,
    /// The end from which the program reads, unless it has a terminal. The sandbox
    /// opens it by its path, so it has to stay open until then.
    input: Option<PipeReader>,
    writer: Option<PipeWriter>,
    ended: oneshot::Receiver<()>,
}

/// The way is open as long as this is there.
pub(in crate::pty) struct Open {
    _end: oneshot::Sender<()>,
    refusals: Refusals,
}

impl Open {
    pub fn refusals(&self) -> Refusals {
        self.refusals.clone()
    }
}

impl WayOut {
    /// `None` if nothing may be reached.
    pub fn new(
        network: Network,
        outside: Arc<dyn Outside>,
        has_terminal: bool,
    ) -> io::Result<Option<(Self, Open)>> {
        if network.is_closed() {
            return Ok(None);
        }
        let (ours, theirs) = UnixStream::pair()?;
        let (input, writer) = if has_terminal {
            (None, None)
        } else {
            let (reader, writer) = pipe()?;
            (Some(reader), Some(writer))
        };
        let (end, ended) = oneshot::channel();
        let refusals = Refusals::default();
        let open = Open {
            _end: end,
            refusals: refusals.clone(),
        };
        let rules = Rules {
            network,
            outside,
            refusals,
            patience: proxy::PATIENCE,
            shared: places::shared(),
        };
        let way = Self {
            rules,
            ours,
            theirs: Some(theirs.into()),
            input,
            writer,
            ended,
        };
        Ok(Some((way, open)))
    }

    /// What the program has to get as its standard input. A socket can't be opened
    /// by its path, so it takes this way into the sandbox.
    pub fn socket(&mut self) -> io::Result<OwnedFd> {
        let is_gone = || io::Error::other("the socket is gone");
        self.theirs.take().ok_or_else(is_gone)
    }

    /// Leads to the real standard input of the program, unless it has a terminal.
    pub fn writer(&mut self) -> Option<PipeWriter> {
        self.writer.take()
    }

    /// Where the sandbox opens this program, and the real standard input. The path
    /// of the first still works if the file was replaced by a newer one.
    pub fn paths(&self) -> [PathBuf; 2] {
        let of_us = PathBuf::from(format!("/proc/{}", std::process::id()));
        let input = self.input.as_ref();
        let input = input.map(|input| of_us.join("fd").join(input.as_raw_fd().to_string()));
        [of_us.join("exe"), input.unwrap_or_default()]
    }

    /// The command that makes the sockets.
    pub fn command(&self) -> Vec<OsString> {
        let ports = self.ports().map(|port| port.to_string().into());
        HELPER.iter().map(OsString::from).chain(ports).collect()
    }

    fn ports(&self) -> impl Iterator<Item = u16> {
        [PROXY_PORT]
            .into_iter()
            .chain(self.rules.network.local_port)
    }

    /// Takes the sockets once the sandbox says that it is ready, and lets the proxy
    /// listen.
    pub fn open(self) -> io::Result<()> {
        let mut sockets = receive(&self.ours)?.into_iter().map(TcpListener::from);
        let missing = || io::Error::from(ErrorKind::InvalidData);
        let proxy = sockets.next().ok_or_else(missing)?;
        let local = sockets.next();
        if local.is_some() != self.rules.network.local_port.is_some() {
            return Err(missing());
        }
        proxy::start(Listeners { proxy, local }, self.rules, self.ended)
    }
}

/// What this program does in the sandbox: it listens at each of these ports, and
/// sends the sockets through its standard input.
pub fn open_network(ports: &[u16]) -> io::Result<()> {
    let sockets = ports.iter();
    let sockets = sockets.map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)));
    let sockets = sockets.collect::<io::Result<Vec<_>>>()?;
    send(&io::stdin(), &sockets)
}

fn send(way: &impl AsFd, sockets: &[TcpListener]) -> io::Result<()> {
    let sockets: Vec<_> = sockets.iter().map(AsFd::as_fd).collect();
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST_SOCKETS))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !control.push(SendAncillaryMessage::ScmRights(&sockets)) {
        return Err(ErrorKind::InvalidInput.into());
    }
    sendmsg(
        way,
        &[IoSlice::new(b"\n")],
        &mut control,
        SendFlags::empty(),
    )?;
    Ok(())
}

/// They are there already, so this doesn't wait.
fn receive(way: &UnixStream) -> io::Result<Vec<OwnedFd>> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST_SOCKETS))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut byte = [0];
    // No program that starts meanwhile may inherit them.
    let flags = RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT;
    recvmsg(way, &mut [IoSliceMut::new(&mut byte)], &mut control, flags)?;
    let sockets = control.drain().filter_map(|message| match message {
        RecvAncillaryMessage::ScmRights(sockets) => Some(sockets),
        _ => None,
    });
    Ok(sockets.flatten().collect())
}

#[cfg(test)]
mod tests {
    use rustix::io::{FdFlags, fcntl_getfd};

    use super::*;

    #[test]
    fn no_other_program_inherits_the_sockets() {
        let (ours, theirs) = UnixStream::pair().expect("a pair");
        let listen = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        send(&theirs, &[listen(), listen()]).expect("should send");
        let sockets = receive(&ours).expect("should arrive");
        assert_eq!(sockets.len(), 2);
        for socket in sockets {
            let flags = fcntl_getfd(&socket).expect("it is open");
            assert!(flags.contains(FdFlags::CLOEXEC));
        }
    }
}
