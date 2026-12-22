//! Nothing is connected to Jira or GitHub yet, so there must be no HTTP client.

use std::process::Command;

#[test]
fn no_network_libraries() {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let output = Command::new(env!("CARGO"))
        .args(["tree", "--offline", "--locked", "-e", "normal"])
        .args(["--prefix", "none", "--manifest-path", manifest])
        .output()
        .expect("cargo tree should run");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let tree = String::from_utf8(output.stdout).expect("cargo prints UTF-8");

    assert!(tree.starts_with("cruisectl "), "{tree}");
    let banned: Vec<&str> = tree
        .lines()
        .filter(|line| {
            ["reqwest", "hyper", "octocrab"]
                .iter()
                .any(|name| line.starts_with(name))
        })
        .collect();
    assert!(banned.is_empty(), "{banned:?}");
}
