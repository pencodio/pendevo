//! URL rewriting follows the folder (roadmap 37.7): when a project folder is read again (a
//! watched file of the project folder changed, the window got focus or the project page
//! opened) and the Auto setting of a running Nginx project now picks another mode, the
//! project's `nginx.conf` is written again and its Nginx reloads, on a worker thread. php-cgi
//! keeps running. A stopped project gets the new mode at its next start, which writes the
//! config anyway. The web root (`public/`) itself is not watched, so its `.htaccess` is read
//! at those moments only (roadmap 39.7).

use super::{Core, Event};
use crate::api::NoticeLevel;
use crate::project::{ProjectId, Runtime};
use crate::services::{Installed, ProjectFolders, generate_nginx_conf};
use crate::settings::WebServerKind;

impl Core {
    /// Reads a project folder again and, when the URL rewriting in effect of its running
    /// Nginx changed, reloads that Nginx with the new config.
    ///
    /// * `index` - the project's place in the list.
    pub(super) fn reread_folder(&mut self, index: usize) {
        let running = self.projects[index].nginx_running();
        self.reread_folder_as(index, running);
    }

    /// Reads a project folder again, as [`Core::reread_folder`] does, for a project whose
    /// Nginx runs or not.
    ///
    /// * `index` - the project's place in the list.
    /// * `running` - whether the project's Nginx runs and can take a reload.
    fn reread_folder_as(&mut self, index: usize, running: bool) {
        let entry = &mut self.projects[index];
        let before = entry.url_rewriting.as_ref().map(|found| found.mode);
        entry.read_folder();
        let after = entry.url_rewriting.as_ref().map(|found| found.mode);
        if running && before.is_some() && before != after {
            self.reload_nginx_config(index);
        }
    }

    /// Writes a PHP project's `nginx.conf` again from its settings and folder, and reloads
    /// its Nginx on a worker thread; the end comes back as [`Event::ProjectNginxReloaded`].
    /// Does nothing for an Apache or Node.js project.
    ///
    /// * `index` - the project's place in the list.
    pub(super) fn reload_nginx_config(&mut self, index: usize) {
        let project = self.projects[index].project.clone();
        let Runtime::Php(php) = &project.runtime else {
            return;
        };
        if php.web_server.kind != WebServerKind::Nginx {
            return;
        }
        let name = project.name.clone();
        let generated = Installed::scan(&self.paths, &project)
            .map_err(|error| error.to_string())
            .and_then(|installed| {
                generate_nginx_conf(&self.paths, &project, &self.settings, &installed)
                    .map(|text| (installed, text))
                    .map_err(|error| error.to_string())
            });
        let (installed, text) = match generated {
            Ok(found) => found,
            Err(error) => {
                self.on_nginx_reloaded(&name, Err(error));
                return;
            }
        };
        let folders = ProjectFolders::of(&self.paths, &name);
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = crate::runtime::project::reload_project_nginx(
                &folders,
                &installed.web_server_dir,
                &text,
            );
            let _ = events.send(Event::ProjectNginxReloaded { name, result });
        });
    }

    /// Applies the end of a reload of a project's Nginx: a failure is shown, a success is
    /// quiet (the project page shows the mode in effect).
    ///
    /// * `name` - the project.
    /// * `result` - the reload's result.
    pub(super) fn on_nginx_reloaded(&mut self, name: &ProjectId, result: Result<(), String>) {
        if let Err(error) = result {
            self.notify(
                NoticeLevel::Warning,
                format!("{name}: Nginx did not take the new URL rewriting. {error}"),
            );
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ComponentKind;
    use crate::paths::Paths;
    use crate::project::Project;
    use crate::project_check::url_rewriting::RewriteMode;

    /// Makes a test folder with an engine that has one stopped PHP project on Nginx, whose
    /// folder holds only `index.php`.
    fn test_core(name: &str) -> (std::path::PathBuf, Core) {
        let root =
            std::env::temp_dir().join(format!("pendevo-rewrite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        crate::builds::resolve::fake_build(&paths.bin(), ComponentKind::Php, "8.4.15", "8.4.15");
        crate::builds::resolve::fake_build(&paths.bin(), ComponentKind::Nginx, "1.30.8", "1.30.8");
        let folder = root.join("www").join("site");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("index.php"), "<?php").unwrap();
        let mut project: Project = crate::project::tests::php_project("site", 8095, 9195);
        project.folder = folder;
        if let Runtime::Php(php) = &mut project.runtime {
            php.php = "8.4.15".to_owned();
        }
        crate::project::save(paths.data(), &project).unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let repaint: super::super::Repaint = std::sync::Arc::new(|| {});
        let core = Core::load(paths, slot, repaint).0;
        (root, core)
    }

    fn mode(core: &Core) -> (RewriteMode, String) {
        let found = core.projects[0]
            .url_rewriting
            .clone()
            .expect("a PHP project");
        (found.mode, found.reason)
    }

    /// A stopped project follows the folder in its view; nothing is written or reloaded.
    #[test]
    fn a_stopped_project_follows_the_folder_without_a_reload() {
        let (root, mut core) = test_core("stopped");
        let folder = core.projects[0].project.folder.clone();
        assert_eq!(
            mode(&core),
            (
                RewriteMode::FilesOnly,
                "no front controller found".to_owned()
            )
        );
        std::fs::write(folder.join(".htaccess"), "RewriteRule ^ index.php [L]\n").unwrap();
        core.on_folder_changed(&folder);
        assert_eq!(
            mode(&core),
            (
                RewriteMode::FrontController,
                ".htaccess sends to index.php".to_owned()
            )
        );
        let config = ProjectFolders::of(&core.paths, &core.projects[0].project.name)
            .etc
            .join("nginx.conf");
        assert!(
            !config.exists(),
            "a stopped project's config is not written"
        );
        let reloads = core
            .events_in
            .try_iter()
            .chain(
                core.events_in
                    .recv_timeout(std::time::Duration::from_millis(300))
                    .ok(),
            )
            .filter(|event| matches!(event, Event::ProjectNginxReloaded { .. }))
            .count();
        assert_eq!(reloads, 0, "no reload was started");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The watch holds the project folder but never its web root: a watched `public/` kept
    /// Windows from renaming the project folder or moving it to the Recycle Bin (roadmap
    /// 39.7). The web root's `.htaccess` is read when the project page opens, and the code
    /// folder of a project being deleted is not watched while it moves.
    #[test]
    fn the_watch_leaves_the_web_root_alone_and_the_page_open_reads_its_htaccess() {
        let (root, mut core) = test_core("web-root");
        let folder = core.projects[0].project.folder.clone();
        let public = folder.join("public");
        std::fs::create_dir_all(&public).unwrap();
        std::fs::write(public.join("index.php"), "<?php").unwrap();
        core.projects[0].project.web_root = "public".to_owned();
        let name = core.projects[0].project.name.clone();

        let watched = core.folders_to_watch();
        assert!(watched.contains(&folder), "{watched:?}");
        assert!(
            !watched.iter().any(|watched| watched.starts_with(&public)),
            "the web root is not watched: {watched:?}"
        );

        core.handle(crate::api::Command::CheckProject(name.clone()));
        assert_eq!(mode(&core).0, RewriteMode::FilesOnly);
        std::fs::write(public.join(".htaccess"), "RewriteRule ^ index.php [L]\n").unwrap();
        core.handle(crate::api::Command::CheckProject(name));
        assert_eq!(
            mode(&core),
            (
                RewriteMode::FrontController,
                ".htaccess sends to index.php".to_owned()
            )
        );

        core.projects[0].code_removal = Some(crate::api::CodeRemoval::MovingToRecycleBin);
        assert!(
            !core.folders_to_watch().contains(&folder),
            "a folder being moved is not watched"
        );
        core.projects[0].code_removal = None;
        assert!(core.folders_to_watch().contains(&folder));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A watched file that changes the mode of a running project writes its config with the
    /// new mode and asks Nginx to reload; the fake `nginx.exe` cannot run, so the failure is
    /// shown.
    #[test]
    fn a_changed_watched_file_rewrites_the_config_and_reloads_nginx() {
        let (root, mut core) = test_core("running");
        let folder = core.projects[0].project.folder.clone();
        std::fs::write(folder.join("artisan"), "").unwrap();
        std::fs::create_dir_all(folder.join("public")).unwrap();
        std::fs::write(folder.join("public").join("index.php"), "<?php").unwrap();
        // The watch reads the folder again while the project's Nginx runs.
        core.reread_folder_as(0, true);
        assert_eq!(
            mode(&core),
            (RewriteMode::FrontController, "Laravel detected".to_owned())
        );
        let (name, result) = loop {
            let event = core
                .events_in
                .recv_timeout(std::time::Duration::from_secs(20))
                .expect("the reload did not end");
            if let Event::ProjectNginxReloaded { name, result } = event {
                break (name, result);
            }
        };
        assert_eq!(name.as_str(), "site");
        assert!(result.is_err(), "the fake nginx.exe cannot reload");
        let config = ProjectFolders::of(&core.paths, &name)
            .etc
            .join("nginx.conf");
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(
            text.contains("try_files $uri $uri/ /index.php?$args;"),
            "{text}"
        );
        core.on_nginx_reloaded(&name, result);
        let shown = core.notices.iter().any(|notice| {
            notice
                .text
                .contains("Nginx did not take the new URL rewriting")
        });
        assert!(shown, "the failure is shown");
        let _ = std::fs::remove_dir_all(&root);
    }
}
