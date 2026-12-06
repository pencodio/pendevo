// 1.4, 1.4b, 1.4c, 1.4d, 1.4e, 1.4f, 1.4g: the New project form and the command it sends.

//! The form of New project (spec: 1.4): what the user typed or picked, the values filled in
//! until they do, and the [`CreateProject`] command built from it.

use std::path::{Path, PathBuf};

use pendevo_core::api::{CreateProject, RuntimeRequest, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::ports::Port;
use pendevo_core::project::{
    Commands, JsEngine, JsRuntime, PhpRuntime, ProjectId, Runtime, Template, WebServer,
};
use pendevo_core::settings::WebServerKind;
use pendevo_core::templates::{
    ViteFlavour, choices, default_commands, needs_php, node_minimum, php_folder_wants_node,
};

use crate::ui::dialogs::on_start;
use crate::ui::format;
use crate::ui::widgets::multi_select;

use super::runtime::{default_server, default_version, node_allowed};

/// The runtime picked in the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    Php,
    Node,
    Bun,
}

/// The New project form.
#[derive(Debug, Clone)]
pub struct Form {
    pub template: Template,
    pub name: String,
    /// The user typed a name; it is no longer suggested.
    pub name_edited: bool,
    pub folder: String,
    /// The user typed or picked a folder; it no longer follows the name.
    pub folder_edited: bool,
    /// The domain without its suffix (`.localhost` or the one set in Settings).
    pub domain: String,
    /// The user typed a domain; it no longer follows the name.
    pub domain_edited: bool,
    pub aliases: String,
    pub runtime: RuntimeKind,
    pub php: String,
    pub web_server: WebServerKind,
    pub server_version: String,
    pub node: String,
    /// The Node.js of a PHP project other than Laravel (design updates AG.1); empty for None.
    pub php_node: String,
    /// The user picked the Node.js of a PHP project; Existing folder no longer suggests one.
    pub php_node_edited: bool,
    /// The folder Existing folder last suggested the Node.js of a PHP project for, so the
    /// folder is looked at only when it changes.
    pub php_node_folder: Option<String>,
    pub bun: String,
    /// The port typed by the user; empty for Auto.
    pub port: String,
    pub vite: ViteFlavour,
    /// The commands from On start commands, or `None` for the template's defaults.
    pub commands: Option<Commands>,
    /// On start commands is open on top of this dialog.
    pub editing_commands: Option<on_start::Form>,
    /// The name of the project being created, while the core works on it.
    pub creating: Option<String>,
    /// The newest task id in the snapshot when Create was clicked. The creation's task is
    /// newer, so an earlier create of the same name (one that was cancelled) is never read as
    /// this one.
    pub creating_after: u64,
    /// The creation's task has been in a snapshot. A task leaves the snapshot a few seconds
    /// after it ends; once it was seen, its absence means the create has ended.
    pub creating_seen: bool,
    /// Why the last create failed.
    pub error: Option<String>,
    /// The database instances the project starts with, by name.
    pub start_with: Vec<String>,
    /// The user changed Start with; it no longer follows the template's suggestion.
    pub start_with_edited: bool,
    /// The Start with list is open.
    pub start_with_open: bool,
}

impl Form {
    /// Creates an empty form for a template; names, folders and versions are filled in on
    /// the first frame.
    ///
    /// * `template` - the selected template.
    pub fn new(template: Template) -> Form {
        let runtime = match needs_php(template) {
            Some(false) => RuntimeKind::Node,
            _ => RuntimeKind::Php,
        };
        Form {
            template,
            name: String::new(),
            name_edited: false,
            folder: String::new(),
            folder_edited: false,
            domain: String::new(),
            domain_edited: false,
            aliases: String::new(),
            runtime,
            php: String::new(),
            web_server: WebServerKind::Apache,
            server_version: String::new(),
            node: String::new(),
            php_node: String::new(),
            php_node_edited: false,
            php_node_folder: None,
            bun: String::new(),
            port: String::new(),
            vite: ViteFlavour::React,
            commands: None,
            editing_commands: None,
            creating: None,
            creating_after: 0,
            creating_seen: false,
            error: None,
            start_with: Vec::new(),
            start_with_edited: false,
            start_with_open: false,
        }
    }

    /// Picks another template: the runtime follows what it needs and the commands go back to
    /// its defaults.
    ///
    /// * `template` - the new template.
    pub(super) fn set_template(&mut self, template: Template) {
        if self.template == template {
            return;
        }
        self.template = template;
        match needs_php(template) {
            Some(true) => self.runtime = RuntimeKind::Php,
            Some(false) if self.runtime == RuntimeKind::Php => self.runtime = RuntimeKind::Node,
            _ => {}
        }
        self.commands = None;
        if !self.name_edited {
            self.name.clear();
        }
    }

    /// Returns the selected Node.js or Bun version.
    pub(super) fn js_version(&self) -> &str {
        if self.runtime == RuntimeKind::Bun {
            &self.bun
        } else {
            &self.node
        }
    }

    /// Returns whether this is a Blank project, with PHP, Node.js or Bun (1.4b, 1.4g): it
    /// offers "Open a terminal in the folder after creating".
    pub(super) fn is_blank(&self) -> bool {
        self.template == Template::Blank
    }

    /// Returns the Node.js a PHP project gets: Laravel's required one, or the one picked for
    /// the other PHP templates. `None` for None, and for Node.js and Bun projects.
    pub(super) fn php_node_pin(&self) -> Option<String> {
        if self.runtime != RuntimeKind::Php {
            return None;
        }
        let pin = if self.template == Template::Laravel {
            &self.node
        } else {
            &self.php_node
        };
        if pin.is_empty() {
            None
        } else {
            Some(pin.clone())
        }
    }

    /// Fills what the user has not typed: a free name, the folder and domain from the name,
    /// and the default versions.
    ///
    /// * `snapshot` - the projects, folders, settings and components.
    pub(super) fn fill(&mut self, snapshot: &Snapshot) {
        if !self.name_edited && self.name.is_empty() {
            let taken = |name: &str| snapshot.projects.iter().any(|view| view.name() == name);
            self.name = choices::free_name(&taken, choices::suggested_name(self.template));
        }
        if !self.folder_edited {
            self.folder = snapshot
                .folders
                .projects
                .join(&self.name)
                .display()
                .to_string();
        }
        if !self.domain_edited {
            self.domain = self.name.clone();
        }
        let defaults = &snapshot.settings.defaults;
        if self.php.is_empty() {
            self.php = default_version(snapshot, ComponentKind::Php, &defaults.php, None);
        }
        if self.server_version.is_empty() {
            self.server_version = default_server(snapshot, self.web_server);
        }
        // A template that needs a newer Node.js than the picked one gets the default among
        // the builds it allows.
        let minimum = node_minimum(self.template);
        if self.node.is_empty() || !node_allowed(snapshot, &self.node, minimum) {
            self.node = default_version(snapshot, ComponentKind::Node, &defaults.node, minimum);
        }
        if self.bun.is_empty() {
            self.bun = default_version(snapshot, ComponentKind::Bun, &defaults.bun, None);
        }
        // Existing folder with a package.json suggests the default Node.js for a PHP project
        // instead of None, until the user picks one.
        if self.template == Template::Existing
            && self.runtime == RuntimeKind::Php
            && !self.php_node_edited
            && self.php_node_folder.as_deref() != Some(self.folder.as_str())
        {
            let folder = self.folder.trim();
            self.php_node = if !folder.is_empty() && php_folder_wants_node(Path::new(folder)) {
                default_version(snapshot, ComponentKind::Node, &defaults.node, None)
            } else {
                String::new()
            };
            self.php_node_folder = Some(self.folder.clone());
        }
        // Joomla, WordPress and Laravel start with the first MySQL or MariaDB instance until
        // the user picks; an instance that was removed meanwhile leaves the list.
        let choices = multi_select::Choice::all(snapshot);
        if self.start_with_edited {
            self.start_with
                .retain(|name| choices.iter().any(|choice| choice.name == *name));
        } else {
            self.start_with = multi_select::suggested(self.template, &choices);
        }
    }

    /// Returns a runtime with the picked versions, for the template's default commands.
    fn runtime_for_defaults(&self) -> Runtime {
        match self.runtime {
            RuntimeKind::Php => Runtime::Php(PhpRuntime {
                php: self.php.clone(),
                web_server: WebServer {
                    kind: self.web_server,
                    version: self.server_version.clone(),
                },
                backend_port: Port(0),
                fastcgi_port: Port(0),
                workers: 1,
                node: self.php_node_pin(),
            }),
            RuntimeKind::Node | RuntimeKind::Bun => Runtime::Js(JsRuntime {
                engine: self.engine(),
                version: self.js_version().to_owned(),
                app_port: Port(0),
            }),
        }
    }

    /// Returns Node.js or Bun.
    pub(super) fn engine(&self) -> JsEngine {
        if self.runtime == RuntimeKind::Bun {
            JsEngine::Bun
        } else {
            JsEngine::Node
        }
    }

    /// Returns the On start commands the project will get: the edited ones, or the
    /// template's defaults. `None` for Existing folder, whose commands come from the folder.
    pub(super) fn shown_commands(&self) -> Option<Commands> {
        if let Some(commands) = &self.commands {
            return Some(commands.clone());
        }
        if self.template == Template::Existing {
            return None;
        }
        let (commands, _) = default_commands(
            self.template,
            &self.runtime_for_defaults(),
            std::path::Path::new(""),
        );
        Some(commands)
    }

    /// Returns the command that creates the project, or why it cannot be created yet.
    ///
    /// * `snapshot` - the existing projects and components.
    /// * `open_terminal` - "Open a terminal in the folder after creating".
    pub(super) fn request(
        &self,
        snapshot: &Snapshot,
        open_terminal: bool,
    ) -> Result<CreateProject, String> {
        let name = self.name.trim();
        let id = ProjectId::new(name)?;
        for view in &snapshot.projects {
            if view.project.name == id {
                return Err(format!("A project named {name} already exists."));
            }
        }
        let folder = self.folder.trim();
        if folder.is_empty() {
            return Err("Pick a folder for the project.".to_owned());
        }
        let folder = PathBuf::from(folder);
        for view in &snapshot.projects {
            if view.project.folder == folder {
                return Err(format!(
                    "That folder belongs to the project {}.",
                    view.name()
                ));
            }
        }
        let suffix = &snapshot.settings.proxy.domain_suffix;
        let domain = choices::full_domain(&self.domain, suffix)?;
        let aliases = choices::parse_aliases(&self.aliases, suffix)?;
        for view in &snapshot.projects {
            let mut used = vec![view.project.domain.clone()];
            used.extend(view.project.aliases.iter().cloned());
            for name in std::iter::once(&domain).chain(aliases.iter()) {
                if used.contains(name) {
                    return Err(format!("{name} is used by the project {}.", view.name()));
                }
            }
        }
        let port = match self.port.trim() {
            "" => None,
            text => match text.parse::<u16>() {
                Ok(number) if number > 0 => Some(Port(number)),
                _ => return Err("The port must be a number from 1 to 65535.".to_owned()),
            },
        };
        let runtime = match self.runtime {
            RuntimeKind::Php => {
                if self.php.is_empty() {
                    return Err("No PHP version is installed or in the catalog.".to_owned());
                }
                if self.server_version.is_empty() {
                    return Err(format!(
                        "No {} version is installed or in the catalog.",
                        format::web_server_name(self.web_server)
                    ));
                }
                RuntimeRequest::Php {
                    php: self.php.clone(),
                    web_server: self.web_server,
                    web_server_version: self.server_version.clone(),
                    node: self.php_node_pin(),
                }
            }
            RuntimeKind::Node | RuntimeKind::Bun => {
                if self.js_version().is_empty() {
                    return Err(format!(
                        "No {} version is installed or in the catalog.",
                        format::engine_full_name(self.engine())
                    ));
                }
                RuntimeRequest::Js {
                    engine: self.engine(),
                    version: self.js_version().to_owned(),
                }
            }
        };
        Ok(CreateProject {
            name: name.to_owned(),
            folder,
            domain,
            aliases,
            template: self.template,
            runtime,
            commands: self.commands.clone(),
            vite: self.vite,
            port,
            open_terminal: self.is_blank() && open_terminal,
            start_with: self.start_with.clone(),
            web_root: None,
        })
    }
}

/// Opens the Windows folder picker and takes the picked folder. For Existing folder an
/// untouched name follows the folder's name.
///
/// * `form` - the form.
/// * `snapshot` - for the projects folder the picker starts in.
pub(super) fn browse(form: &mut Form, snapshot: &Snapshot) {
    let picked = rfd::FileDialog::new()
        .set_directory(&snapshot.folders.projects)
        .pick_folder();
    let Some(folder) = picked else {
        return;
    };
    form.folder = folder.display().to_string();
    form.folder_edited = true;
    if !form.name_edited
        && let Some(name) = folder.file_name()
    {
        form.name = choices::name_from(&name.to_string_lossy());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pendevo_core::project::InstallStep;

    #[test]
    fn domains_get_their_suffix() {
        assert_eq!(
            choices::full_domain("Shop", "localhost").unwrap(),
            "shop.localhost"
        );
        assert_eq!(
            choices::full_domain("api.shop.localhost", "localhost").unwrap(),
            "api.shop.localhost"
        );
        assert!(choices::full_domain("shop_1", "localhost").is_err());
        assert_eq!(
            choices::parse_aliases("j5, admin.localhost", "localhost").unwrap(),
            vec!["j5.localhost".to_owned(), "admin.localhost".to_owned()]
        );
        assert_eq!(choices::full_domain("shop", "test").unwrap(), "shop.test");
        assert_eq!(
            choices::full_domain("shop.test", "test").unwrap(),
            "shop.test"
        );
        assert_eq!(
            choices::full_domain("shop.localhost", "test").unwrap(),
            "shop.localhost"
        );
    }

    /// Every PHP template sends the picked Node.js: None by default, Laravel the newest build
    /// Vite runs on. Blank PHP opens a terminal like Blank Node.js.
    #[test]
    fn php_templates_send_their_node() {
        let snapshot = crate::dev::fixtures::snapshot("1.4");
        let node = default_version(&snapshot, ComponentKind::Node, &None, None);
        assert!(!node.is_empty());
        for template in [Template::Blank, Template::Joomla, Template::WordPress] {
            let mut form = Form::new(template);
            form.fill(&snapshot);
            let request = form.request(&snapshot, true).unwrap();
            let RuntimeRequest::Php { node: picked, .. } = &request.runtime else {
                panic!("PHP expected")
            };
            assert_eq!(*picked, None, "{template:?}");
            assert_eq!(request.open_terminal, template == Template::Blank);
            form.php_node = node.clone();
            let request = form.request(&snapshot, false).unwrap();
            let RuntimeRequest::Php { node: picked, .. } = &request.runtime else {
                panic!("PHP expected")
            };
            assert_eq!(picked.as_deref(), Some(node.as_str()), "{template:?}");
            assert!(!request.open_terminal);
            // With a Node.js, the On start summary names npm install too.
            let commands = form.shown_commands().unwrap();
            assert_eq!(
                commands.install,
                vec![InstallStep::Composer, InstallStep::Node]
            );
        }
        let mut laravel = Form::new(Template::Laravel);
        laravel.fill(&snapshot);
        let request = laravel.request(&snapshot, true).unwrap();
        let RuntimeRequest::Php { node: picked, .. } = &request.runtime else {
            panic!("PHP expected")
        };
        assert_eq!(picked.as_deref(), Some(node.as_str()));
        assert!(!request.open_terminal);
    }

    /// Existing folder on PHP suggests the default Node.js when the folder has a package.json,
    /// and None when it has not.
    #[test]
    fn an_existing_php_folder_with_package_json_preselects_node() {
        let snapshot = crate::dev::fixtures::snapshot("1.4");
        let folder =
            std::env::temp_dir().join(format!("pendevo-new-php-node-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut form = Form::new(Template::Existing);
        form.runtime = RuntimeKind::Php;
        form.folder = folder.display().to_string();
        form.folder_edited = true;
        form.fill(&snapshot);
        assert!(form.php_node.is_empty());

        std::fs::write(folder.join("package.json"), "{}").unwrap();
        let mut form = Form::new(Template::Existing);
        form.runtime = RuntimeKind::Php;
        form.folder = folder.display().to_string();
        form.folder_edited = true;
        form.fill(&snapshot);
        assert_eq!(
            form.php_node,
            default_version(&snapshot, ComponentKind::Node, &None, None)
        );
        // A pick made by the user stays.
        form.php_node.clear();
        form.php_node_edited = true;
        form.php_node_folder = None;
        form.fill(&snapshot);
        assert!(form.php_node.is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn folder_names_become_project_names() {
        assert_eq!(choices::name_from("My Shop (old)"), "my-shop-old");
    }
}
