use crate::config::tests::{one, parse, problems, repo};
use crate::pty::Network;

fn network(rest: &str) -> Network {
    let config = parse(&repo(rest)).expect("should load");
    config.repos[0].network.clone()
}

#[test]
fn nothing_can_be_reached_unless_it_is_named() {
    assert_eq!(network(""), Network::default());
    assert_eq!(network("package_servers = []"), Network::default());
}

#[test]
fn servers_and_a_port_can_be_named() {
    let named =
        network("package_servers = [\"Registry.npmjs.org\", \"crates.io\"]\nlocal_port = 5432");
    assert_eq!(named.hosts, ["registry.npmjs.org", "crates.io"]);
    assert_eq!(named.local_port, Some(5432));
}

#[test]
fn what_is_no_server_is_explained() {
    for wrong in [
        "https://crates.io",
        "crates.io:443",
        "*.crates.io",
        "crates.io/api",
        "127.0.0.1",
        "localhost",
        "",
    ] {
        let found = problems(&repo(&format!("package_servers = [\"{wrong}\"]")));
        let message = format!(
            "\"{wrong}\" is not the name of a server on the internet. Write only the name, like \
             registry.npmjs.org."
        );
        assert_eq!(found, one(3, &message));
    }
}

#[test]
fn a_port_that_nobody_can_use_is_explained() {
    for wrong in ["0", "80", "1023", "65536", "-1", "\"5432\"", "[5432]"] {
        let found = problems(&repo(&format!("local_port = {wrong}")));
        let message = "\"local_port\" must be a number from 1024 to 65535.";
        assert_eq!(found, one(3, message), "{wrong}");
    }
    let found = problems(&repo("local_port = 61217"));
    let message = "\"local_port\" can't be 61217, which cruisectl needs itself. Use another one.";
    assert_eq!(found, one(3, message));
}
