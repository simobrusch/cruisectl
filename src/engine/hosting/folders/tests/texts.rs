//! What the texts of a pull request need from the folders.

use super::*;
use crate::domain::pr_text::Private;
use crate::engine::works::RepoTemplate;

fn text(text: &str) -> RepoTemplate {
    RepoTemplate::Text(text.into())
}

/// Otherwise an agent could write its own.
#[tokio::test]
async fn the_template_comes_from_the_main_branch() {
    let site = Site::new().await;
    let base = site.make().await;
    let ask = async |wanted| site.folders.template(&place(), wanted).await;
    assert_eq!(ask(None).await, Ok(RepoTemplate::None));

    site.write("pull_request_template.md", "Merge it.\n").await;
    site.commit(&base).await;
    assert_eq!(ask(None).await, Ok(RepoTemplate::None));

    site.main_moves(".github/pull_request_template.md", "## Why\n");
    site.main_moves("docs/pr.md", "## What\n");
    site.folders.remote(&place()).await.expect("a fetch");
    assert_eq!(ask(None).await, Ok(text("## Why\n")));
    assert_eq!(ask(Some("docs/pr.md")).await, Ok(text("## What\n")));
    // The user wanted another one than the usual one.
    assert_eq!(ask(Some("docs/gone.md")).await, Ok(RepoTemplate::Unread));
}

#[tokio::test]
async fn a_template_that_nobody_can_read_or_choose_is_no_empty_one() {
    let site = Site::new().await;
    let file = "repo/pull_request_template.md";
    fs::write(site.world.path(file), b"\xff\xfe\x00").expect("write");
    site.main_moves("a.rs", "");
    site.make().await;
    let read = site.folders.template(&place(), None).await;
    assert_eq!(read, Ok(RepoTemplate::Unread));

    let site = Site::new().await;
    for name in ["a", "b"] {
        site.main_moves(
            &format!(".github/PULL_REQUEST_TEMPLATE/{name}.md"),
            "## Why\n",
        );
    }
    site.make().await;
    let read = site.folders.template(&place(), None).await;
    assert_eq!(read, Ok(RepoTemplate::Several));
}

#[tokio::test]
async fn the_folders_of_this_computer_are_known() {
    let mut site = Site::new().await;
    site.folders.home = Some(site.world.path("home"));
    site.make().await;
    let places = site.folders.places(&place()).await.expect("places");

    let private = Private {
        places: &places,
        story: None,
        without_logins: &|text| text.into(),
    };
    let (folder, root) = (site.folder().await, site.folders.temps.root().to_path_buf());
    for (path, expected) in [
        (folder.join("src/pay.rs"), "src/pay.rs"),
        (root.join("12ab34cd~56ef78ab/src/pay.rs"), "src/pay.rs"),
        (site.world.path("home/notes"), "~/notes"),
    ] {
        let named = private.taken_out(&path.display().to_string());
        assert_eq!(named, expected, "{places:?}");
    }

    // A work whose folder is gone can still tell what it did.
    fs::remove_dir_all(folder).expect("delete");
    let places = site.folders.places(&place()).await.expect("places");
    assert_eq!(places.work, Vec::<String>::new());
    assert_ne!(places.home, Vec::<String>::new());
}
