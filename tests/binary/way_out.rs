//! The command with which the engine opens the network of a sandbox.

use std::io::{IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::net::{TcpListener, TcpStream};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};

#[path = "../../src/pty/network/tests/kept_port.rs"]
mod kept_port;
use kept_port::KeptPort;

#[test]
fn it_hands_over_a_socket_for_each_port() {
    // In a sandbox, nobody else has a port. Here, others can want one too.
    let kept = [KeptPort::new(), KeptPort::new()];
    let ports = kept.each_ref().map(|kept| kept.address().port());
    let (ours, theirs) = UnixStream::pair().expect("a pair");
    let mut command = Command::new(env!("CARGO_BIN_EXE_cruisectl"));
    command
        .arg("open-network")
        .args(ports.map(|port| port.to_string()));
    // Nothing of the user is there in a sandbox.
    let output = command.env_clear().stdin(OwnedFd::from(theirs)).output();
    let output = output.expect("should run");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty() && output.stderr.is_empty());

    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut byte = [0];
    let flags = RecvFlags::CMSG_CLOEXEC;
    recvmsg(
        &ours,
        &mut [IoSliceMut::new(&mut byte)],
        &mut control,
        flags,
    )
    .expect("a message");
    let mut sockets = Vec::new();
    for message in control.drain() {
        if let RecvAncillaryMessage::ScmRights(all) = message {
            sockets.extend(all.map(TcpListener::from));
        }
    }
    assert_eq!(sockets.len(), 2);
    // They go on without the program that made them.
    for (listener, port) in sockets.iter().zip(ports) {
        let mut there = TcpStream::connect(("127.0.0.1", port)).expect("it listens");
        let (mut here, _) = listener.accept().expect("should accept");
        here.write_all(b"hello").expect("should write");
        drop(here);
        let mut text = String::new();
        there.read_to_string(&mut text).expect("should read");
        assert_eq!(text, "hello");
    }
}

#[test]
fn nobody_else_can_use_it() {
    let kept = KeptPort::new();
    let port = kept.address().port().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_cruisectl"));
    command.args(["open-network", &port]);
    let output = command.stdin(Stdio::null()).output().expect("should run");
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).expect("text");
    assert!(
        text.starts_with("Only the engine can use this command"),
        "{text}"
    );
    // Otherwise a taken port would look like a refusal.
    assert!(!text.contains("address in use"), "{text}");
}
