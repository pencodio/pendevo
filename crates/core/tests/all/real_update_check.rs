//! The update check against the real GitHub Releases API of PenDevo (roadmap 27.2). Ignored:
//! run it by hand with `cargo test -p pendevo-core --test all real_update_check:: -- --ignored`.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use pendevo_core::catalog::download::Downloader;
use pendevo_core::update::check;

/// Asks GitHub once, as the app does, and checks that the answer can be read: no release
/// yet, the running version is the newest, or a newer release with its manifest.
#[test]
#[ignore = "asks the real GitHub Releases API"]
fn the_real_release_answer_can_be_read() {
    let downloader = Downloader::new();
    let never = AtomicBool::new(false);
    let mut fetch = |url: &str| {
        downloader.get_text_unless_cancelled_within(url, &never, Duration::from_secs(30))
    };
    match check::check(&mut fetch, "0.0.1") {
        Ok(Some(update)) => {
            println!(
                "PenDevo {} ({} bytes, published {})",
                update.version, update.manifest.size, update.published
            );
            assert!(update.zip_url.starts_with(check::RELEASE_DOWNLOADS));
        }
        Ok(None) => println!("No release is published yet"),
        Err(error) => panic!("the check failed: {error}"),
    }
}
