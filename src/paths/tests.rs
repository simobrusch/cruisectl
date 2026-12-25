use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use tempfile::TempDir;

use super::*;

fn folders(runtime: Option<&str>, temp: &str) -> Folders {
    Folders {
        config: PathBuf::from("/home/alex/.config/cruisectl"),
        data: PathBuf::from("/home/alex/.local/share/cruisectl"),
        runtime: runtime.map(PathBuf::from),
        temp: PathBuf::from(temp),
    }
}

fn profile(name: &str) -> Profile {
    Profile::parse(name).expect("a valid name")
}

fn mode(path: &Path) -> u32 {
    let metadata = fs::metadata(path).expect("the folder should exist");
    metadata.permissions().mode() & 0o777
}

fn all(paths: &Paths) -> [&PathBuf; 6] {
    [
        &paths.config_file,
        &paths.data_dir,
        &paths.database,
        &paths.runtime_dir,
        &paths.socket,
        &paths.lock,
    ]
}

#[test]
fn good_names_are_accepted() {
    let longest = "a".repeat(32);

    for name in ["work", "client-2", "0", &longest] {
        assert_eq!(profile(name).name(), name);
    }
    assert_eq!(Profile::default().name(), "default");
}

#[test]
fn bad_names_are_refused() {
    let too_long = "a".repeat(33);

    for name in ["Work", "../x", "", "a b", "a_b", &too_long] {
        let error = Profile::parse(name).expect_err("should be refused");

        assert!(error.to_string().contains("1 to 32"), "{name:?}: {error}");
    }
}

#[test]
fn demo_is_reserved() {
    let error = Profile::parse("demo").expect_err("should be refused");

    assert!(error.to_string().contains("cruisectl --demo"), "{error}");
    assert_eq!(Profile::demo().name(), "demo");
}

#[test]
fn each_file_has_its_place() {
    let folders = folders(Some("/run/user/501"), "/tmp");

    let paths = Paths::in_folders(&folders, 501, &profile("work"));

    assert_eq!(paths.config_file, folders.config.join("work.toml"));
    assert_eq!(paths.data_dir, folders.data.join("work"));
    assert_eq!(paths.database, paths.data_dir.join("cruisectl.db"));
    assert_eq!(paths.runtime_dir, Path::new("/run/user/501/cruisectl/work"));
    assert_eq!(paths.socket.parent(), Some(&*paths.runtime_dir));
    assert_eq!(paths.lock, paths.data_dir.join("engine.lock"));
}

#[test]
fn without_a_runtime_folder_the_data_folder_is_used() {
    let paths = Paths::in_folders(&folders(None, "/tmp"), 501, &profile("work"));

    assert_eq!(paths.runtime_dir, paths.data_dir.join("run"));
}

#[test]
fn profiles_share_no_path() {
    let long = format!("/{}", "r".repeat(120));

    for runtime in [Some("/run/user/501"), None, Some(long.as_str())] {
        let folders = folders(runtime, "/tmp");
        let one = Paths::in_folders(&folders, 501, &profile("one"));
        let two = Paths::in_folders(&folders, 501, &Profile::demo());

        for path in all(&one) {
            assert!(!all(&two).contains(&path));
        }
    }
}

#[test]
fn a_long_socket_path_moves_to_the_temp_folder() {
    let long = format!("/{}", "r".repeat(120));

    let paths = Paths::in_folders(&folders(Some(&long), "/var/tmp"), 501, &profile("work"));

    assert_eq!(paths.runtime_dir, Path::new("/var/tmp/cruisectl-501/work"));
    assert_eq!(paths.socket.parent(), Some(&*paths.runtime_dir));
}

#[test]
fn a_long_temp_folder_is_not_used_for_the_socket() {
    let long = format!("/{}", "t".repeat(90));
    let name = "n".repeat(32);

    let paths = Paths::in_folders(&folders(Some(&long), &long), 4_294_967_295, &profile(&name));

    assert!(paths.runtime_dir.starts_with("/tmp/cruisectl-4294967295"));
    assert!(paths.socket.as_os_str().len() <= 100);
}

#[test]
fn a_socket_path_of_100_bytes_stays() {
    let runtime = format!(
        "/{}",
        "r".repeat(100 - "//cruisectl/work/engine-0123456789abcdef.sock".len())
    );

    let paths = Paths::in_folders(&folders(Some(&runtime), "/tmp"), 501, &profile("work"));

    assert_eq!(paths.socket.as_os_str().len(), 100);
    assert!(paths.socket.starts_with(&runtime));
}

#[test]
fn real_folders_are_per_profile() {
    let paths = Paths::for_profile(&profile("work")).expect("a home folder");

    assert!(paths.config_file.ends_with("work.toml"));
    assert!(paths.data_dir.ends_with("work"));
    assert!(paths.data_dir.is_absolute());
}

fn temp_paths(temp: &TempDir) -> Paths {
    let folders = Folders {
        config: temp.path().join("config"),
        data: temp.path().join("data"),
        runtime: Some(temp.path().join("runtime")),
        temp: temp.path().to_path_buf(),
    };
    Paths::in_folders(&folders, 501, &profile("work"))
}

#[test]
fn created_folders_are_private() {
    let temp = TempDir::new().expect("temp dir");
    let paths = temp_paths(&temp);

    paths.create_dirs().expect("should create");
    let made = paths.create_socket_dir(&paths.runtime_dir);
    made.expect("should create");

    let config = paths.config_file.parent().expect("has a parent");
    let folders = [config, &paths.data_dir, &paths.log_dir, &paths.runtime_dir];
    assert_eq!(folders.map(mode), [0o700; 4]);
}

#[test]
fn an_open_folder_is_closed_again() {
    let temp = TempDir::new().expect("temp dir");
    let paths = temp_paths(&temp);
    fs::create_dir_all(&paths.data_dir).expect("create");
    fs::set_permissions(&paths.data_dir, fs::Permissions::from_mode(0o755)).expect("chmod");

    paths.create_dirs().expect("should create");

    assert_eq!(mode(&paths.data_dir), 0o700);
}

#[test]
fn a_linked_runtime_folder_is_refused() {
    let temp = TempDir::new().expect("temp dir");
    let paths = temp_paths(&temp);
    let parent = paths.runtime_dir.parent().expect("has a parent");
    let above = parent.parent().expect("has a parent");
    fs::create_dir_all(above).expect("create");
    let elsewhere = temp.path().join("elsewhere");
    fs::create_dir(&elsewhere).expect("create");
    symlink(&elsewhere, parent).expect("link");

    let made = paths.create_socket_dir(&paths.runtime_dir);
    let error = made.expect_err("should refuse");

    assert!(error.to_string().contains("remove it"), "{error}");
}

#[test]
fn without_a_home_folder_nothing_is_put_in_temp() {
    let error = Folders::from_dirs(None, PathBuf::from("/tmp")).expect_err("should fail");

    assert_eq!(error, PathError::NoHome);
    assert_eq!(
        error.to_string(),
        "Could not find your home folder. Set HOME and try again."
    );
}

#[test]
fn a_linked_data_folder_is_used() {
    let temp = TempDir::new().expect("temp dir");
    let folders = Folders {
        config: temp.path().join("config"),
        data: temp.path().join("data"),
        runtime: None,
        temp: temp.path().to_path_buf(),
    };
    let paths = Paths::in_folders(&folders, 501, &profile("work"));
    let elsewhere = temp.path().join("elsewhere");
    fs::create_dir(&elsewhere).expect("create");
    fs::create_dir(&folders.data).expect("create");
    symlink(&elsewhere, &paths.data_dir).expect("link");

    paths.create_dirs().expect("should create");
    let made = paths.create_socket_dir(&paths.runtime_dir);
    made.expect("should create");

    assert_eq!(mode(&elsewhere.join("run")), 0o700);
}

#[test]
fn a_linked_folder_in_temp_is_refused() {
    let temp = TempDir::new().expect("temp dir");
    let long = temp.path().join("r".repeat(120));
    let folders = Folders {
        config: temp.path().join("config"),
        data: temp.path().join("data"),
        runtime: Some(long),
        temp: temp.path().to_path_buf(),
    };
    let paths = Paths::in_folders(&folders, 501, &profile("work"));
    let parent = paths.runtime_dir.parent().expect("has a parent");
    let elsewhere = temp.path().join("elsewhere");
    fs::create_dir(&elsewhere).expect("create");
    symlink(&elsewhere, parent).expect("link");

    let made = paths.create_socket_dir(&paths.runtime_dir);
    let error = made.expect_err("should refuse");

    assert!(error.to_string().contains("remove it"), "{error}");
}

#[test]
fn a_socket_path_that_is_too_long_is_refused_in_plain_words() {
    let temp = TempDir::new().expect("temp dir");
    let good = temp_paths(&temp);
    let long = Paths {
        socket: PathBuf::from("/x".repeat(60)),
        ..good.clone()
    };

    assert_eq!(good.check_socket(), Ok(()));
    let error = long.check_socket().expect_err("fails").to_string();
    assert!(error.contains("is too long: /x/x"), "{error}");
}

#[test]
fn homes_that_share_a_runtime_folder_do_not_share_a_socket() {
    let here = folders(Some("/run/user/501"), "/tmp");
    let there = Folders {
        data: PathBuf::from("/srv/alex/.local/share/cruisectl"),
        ..here.clone()
    };
    let [here, again, there] =
        [&here, &here, &there].map(|folders| Paths::in_folders(folders, 501, &profile("work")));

    assert_eq!(here.socket, again.socket);
    assert_eq!(here.runtime_dir, there.runtime_dir);
    assert_ne!(here.socket, there.socket);
}

#[test]
fn spare_socket_folders_are_the_data_folder_and_short_ones() {
    let normal = folders(Some("/run/user/501"), "/var/tmp");
    let long = Folders {
        data: PathBuf::from("/d".repeat(50)),
        ..normal.clone()
    };
    let bare = folders(None, "/tmp");
    let spare = |folders| Paths::in_folders(folders, 501, &profile("work")).spare_socket_dirs;
    let short = ["/var/tmp/cruisectl-501/work", "/tmp/cruisectl-501/work"].map(PathBuf::from);

    let data = normal.data.join("work/run");
    assert_eq!(spare(&normal), [&[data], &short[..]].concat());
    assert_eq!(spare(&long), short);
    assert!(
        !spare(&bare).contains(&bare.data.join("work/run")),
        "in use"
    );
}

#[test]
fn a_command_at_the_end_of_a_line_gets_the_profile() {
    let flags = " --profile work";
    for command in [
        "cruisectl setup",
        "cruisectl login jira",
        "cruisectl login github",
    ] {
        let message = format!("Run: {command}");
        assert_eq!(with_profile(&message, flags), format!("{message}{flags}"));
        assert_eq!(with_profile(&message, ""), message);
        let more = format!("{message}\nMore.");
        assert_eq!(
            with_profile(&more, flags),
            format!("{message}{flags}\nMore.")
        );
    }
    for other in ["Try: cruisectl --demo", "No.", "cruisectl setup is fine."] {
        assert_eq!(with_profile(other, flags), other);
    }
}

/// Such as one that a program left there.
#[test]
fn a_file_in_place_of_a_socket_folder_is_named() {
    let temp = TempDir::new().expect("temp dir");
    let paths = temp_paths(&temp);
    let folder = temp.path().join("above/work");
    let above = temp.path().join("above");
    let refused = |file: &Path| {
        let error = paths.create_socket_dir(&folder).expect_err("a file");
        let name = file.display();
        let text = format!("{name} is not a folder of yours, so remove it and try again");
        assert_eq!(error.to_string(), text);
        fs::remove_file(file).expect("remove");
    };

    fs::write(&above, "").expect("write");
    refused(&above);
    fs::create_dir(&above).expect("create");
    fs::write(&folder, "").expect("write");
    refused(&folder);

    paths.create_socket_dir(&folder).expect("free now");
}

#[test]
#[should_panic(expected = "Set TMPDIR to a shorter path.")]
fn no_test_gets_to_the_folder_that_all_share() {
    let long = "/d".repeat(60);
    let folders = Folders {
        data: PathBuf::from(&long),
        ..folders(None, &long)
    };
    let paths = Paths::in_folders(&folders, 501, &profile("work"));
    assert_eq!(paths.runtime_dir, Path::new("/tmp/cruisectl-501/work"));

    let _ = paths.create_socket_dir(&paths.runtime_dir);
}
