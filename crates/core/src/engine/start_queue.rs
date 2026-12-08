//! The start order when PenDevo opens and after an update (roadmap milestone 40): on a slow
//! hard disk everything starting at once made the light servers miss their time limit while
//! a database read its files. The Web proxy and Mailpit start first, together; then the
//! database and other instances one at a time, each once the one before runs, failed or ran
//! out of time; then every project together. A failure never holds up the rest.
//!
//! The queue only decides what is next; the engine starts it and asks again on every tick,
//! so nothing waits on the engine thread. While an instance or a project waits here it shows
//! as Starting. A Start or Stop of a waiting item takes it out of the queue.

use std::collections::VecDeque;

use super::Core;
use crate::project::ProjectId;

/// What the queue wants done now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum QueueStep {
    /// Nothing yet: the proxy, Mailpit or the current instance is still starting, or the
    /// queue is empty.
    Wait,
    /// Start this instance; it is the current one until it has settled.
    StartInstance(String),
    /// Start these projects, all together; the queue is empty afterwards.
    StartProjects(Vec<ProjectId>),
}

/// The items still to start, in order.
#[derive(Debug, Default)]
pub(super) struct StartQueue {
    /// The proxy and Mailpit stage has not ended yet.
    wait_for_shared: bool,
    /// The instance that was started last and has not settled yet.
    current: Option<String>,
    /// The instances still to start, in order.
    instances: VecDeque<String>,
    /// The projects still to start.
    projects: Vec<ProjectId>,
}

impl StartQueue {
    /// Adds items to start. Names already waiting are not added twice.
    ///
    /// * `instances` - the instances, in the order they start.
    /// * `projects` - the projects.
    pub fn add(&mut self, instances: Vec<String>, projects: Vec<ProjectId>) {
        self.wait_for_shared = true;
        for name in instances {
            if !self.instances.contains(&name) && self.current.as_ref() != Some(&name) {
                self.instances.push_back(name);
            }
        }
        for name in projects {
            if !self.projects.contains(&name) {
                self.projects.push(name);
            }
        }
    }

    /// Returns whether nothing waits any more.
    pub fn is_empty(&self) -> bool {
        self.current.is_none() && self.instances.is_empty() && self.projects.is_empty()
    }

    /// Returns whether an instance still waits for its turn (the current one does not count:
    /// it shows its own state).
    ///
    /// * `name` - the instance.
    pub fn has_instance(&self, name: &str) -> bool {
        self.instances.iter().any(|waiting| waiting == name)
    }

    /// Returns whether a project still waits for its turn.
    ///
    /// * `name` - the project.
    pub fn has_project(&self, name: &ProjectId) -> bool {
        self.projects.contains(name)
    }

    /// Takes an instance out of the queue: the user started or stopped it.
    ///
    /// * `name` - the instance.
    ///
    /// Returns whether it was waiting.
    pub fn remove_instance(&mut self, name: &str) -> bool {
        let before = self.instances.len();
        self.instances.retain(|waiting| waiting != name);
        self.instances.len() != before
    }

    /// Takes a project out of the queue: the user started or stopped it.
    ///
    /// * `name` - the project.
    ///
    /// Returns whether it was waiting.
    pub fn remove_project(&mut self, name: &ProjectId) -> bool {
        let before = self.projects.len();
        self.projects.retain(|waiting| waiting != name);
        self.projects.len() != before
    }

    /// Forgets everything: PenDevo closes or Windows ends the session.
    pub fn clear(&mut self) {
        *self = StartQueue::default();
    }

    /// Works out what is next.
    ///
    /// * `shared_settled` - neither the Web proxy nor Mailpit is starting.
    /// * `instance_settled` - whether an instance is no longer starting: it runs, failed,
    ///   ran out of time, or is not there any more.
    ///
    /// Returns the step; [`QueueStep::StartInstance`] makes that instance the current one.
    pub fn next_step(
        &mut self,
        shared_settled: bool,
        instance_settled: &dyn Fn(&str) -> bool,
    ) -> QueueStep {
        if self.is_empty() {
            self.wait_for_shared = false;
            return QueueStep::Wait;
        }
        if self.wait_for_shared {
            if !shared_settled {
                return QueueStep::Wait;
            }
            self.wait_for_shared = false;
        }
        if let Some(current) = &self.current {
            if !instance_settled(current) {
                return QueueStep::Wait;
            }
            self.current = None;
        }
        if let Some(next) = self.instances.pop_front() {
            self.current = Some(next.clone());
            return QueueStep::StartInstance(next);
        }
        if self.projects.is_empty() {
            return QueueStep::Wait;
        }
        QueueStep::StartProjects(std::mem::take(&mut self.projects))
    }
}

impl Core {
    /// Starts the Web proxy and Mailpit now, and queues the instances and projects behind
    /// them in the start order.
    ///
    /// * `proxy` - start the Web proxy, when it is installed and stopped.
    /// * `mailpit` - start Mailpit, when it is installed and stopped.
    /// * `instances` - the instances, in the order they start.
    /// * `projects` - the projects, started together after the instances.
    pub(super) fn queue_starts(
        &mut self,
        proxy: bool,
        mailpit: bool,
        instances: Vec<String>,
        projects: Vec<ProjectId>,
    ) {
        if proxy && self.proxy_nginx().is_some() && !self.proxy.is_up() {
            self.start_proxy();
        }
        if mailpit && self.mailpit_version().is_some() && !self.mailpit.is_up() {
            self.start_mailpit();
        }
        if instances.is_empty() && projects.is_empty() {
            return;
        }
        if self.refuses_start_while_closing("The start queue") {
            return;
        }
        let instances = self.light_instances_first(instances);
        self.start_queue.add(instances, projects);
        self.advance_start_queue();
    }

    /// Puts the light instances (Redis, Meilisearch) before the heavy ones; within each
    /// group the order stays as given.
    ///
    /// * `instances` - the instance names, in the order they were listed.
    ///
    /// Returns the names in the order they start.
    fn light_instances_first(&self, instances: Vec<String>) -> Vec<String> {
        let mut light = Vec::new();
        let mut heavy = Vec::new();
        for name in instances {
            let is_light = self
                .instances
                .iter()
                .find(|entry| entry.instance.name == name)
                .is_some_and(|entry| entry.instance.engine.starts_light());
            if is_light {
                light.push(name);
            } else {
                heavy.push(name);
            }
        }
        light.extend(heavy);
        light
    }

    /// Starts what is next in the start queue. Called on every tick of the engine.
    pub(super) fn advance_start_queue(&mut self) {
        if self.start_queue.is_empty() {
            return;
        }
        if self.closing.is_some() || self.session_ended {
            self.clear_start_queue();
            return;
        }
        loop {
            let shared_settled = !self.proxy.is_busy() && !self.mailpit.is_busy();
            let instances = &self.instances;
            let instance_settled = |name: &str| {
                instances
                    .iter()
                    .find(|entry| entry.instance.name == name)
                    .is_none_or(|entry| entry.busy().is_none())
            };
            match self
                .start_queue
                .next_step(shared_settled, &instance_settled)
            {
                QueueStep::Wait => return,
                QueueStep::StartInstance(name) => {
                    self.dirty = true;
                    // Started meanwhile by a project that starts with it, or by the user:
                    // the queue waits for that start instead.
                    let up = self
                        .instance_index(&name)
                        .is_some_and(|index| self.instances[index].is_up());
                    if !up {
                        tracing::info!("Start order: {name} starts now");
                        self.start_instance(&name);
                    }
                }
                QueueStep::StartProjects(projects) => {
                    self.dirty = true;
                    for name in projects {
                        self.start_project(&name);
                    }
                }
            }
        }
    }

    /// Forgets what still waits to start: PenDevo closes or Windows ends the session.
    pub(super) fn clear_start_queue(&mut self) {
        if !self.start_queue.is_empty() {
            tracing::info!("The start queue is cleared; what waited in it is not started");
            self.start_queue.clear();
            self.dirty = true;
        }
    }

    /// Takes an instance out of the start queue, as a Start or Stop of it does.
    ///
    /// * `name` - the instance.
    ///
    /// Returns whether it was waiting there.
    pub(super) fn dequeue_instance(&mut self, name: &str) -> bool {
        let removed = self.start_queue.remove_instance(name);
        if removed {
            self.dirty = true;
        }
        removed
    }

    /// Takes a project out of the start queue, as a Start or Stop of it does.
    ///
    /// * `name` - the project.
    ///
    /// Returns whether it was waiting there.
    pub(super) fn dequeue_project(&mut self, name: &ProjectId) -> bool {
        let removed = self.start_queue.remove_project(name);
        if removed {
            self.dirty = true;
        }
        removed
    }

    /// Returns whether an instance waits in the start queue; it shows as Starting.
    ///
    /// * `name` - the instance.
    pub(super) fn instance_queued(&self, name: &str) -> bool {
        self.start_queue.has_instance(name)
    }

    /// Returns whether a project waits in the start queue; it shows as Starting.
    ///
    /// * `name` - the project.
    pub(super) fn project_queued(&self, name: &ProjectId) -> bool {
        self.start_queue.has_project(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn project(name: &str) -> ProjectId {
        ProjectId::new(name).unwrap()
    }

    fn queue() -> StartQueue {
        let mut queue = StartQueue::default();
        queue.add(
            vec!["mysql-8.4".to_owned(), "redis".to_owned()],
            vec![project("nextjs"), project("nuxt")],
        );
        queue
    }

    #[test]
    fn instances_wait_for_the_proxy_and_mailpit_then_start_one_at_a_time() {
        let mut queue = queue();
        let starting = RefCell::new(Vec::<String>::new());
        let settled = |name: &str| !starting.borrow().iter().any(|busy| busy == name);

        assert_eq!(queue.next_step(false, &settled), QueueStep::Wait);
        assert!(queue.has_instance("mysql-8.4"));

        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartInstance("mysql-8.4".to_owned())
        );
        starting.borrow_mut().push("mysql-8.4".to_owned());
        assert!(
            !queue.has_instance("mysql-8.4"),
            "the current one shows itself"
        );
        // MySQL takes long: the next instance waits, and so do the projects.
        for _ in 0..3 {
            assert_eq!(queue.next_step(true, &settled), QueueStep::Wait);
        }
        assert!(queue.has_instance("redis"));
        assert!(queue.has_project(&project("nextjs")));

        starting.borrow_mut().clear();
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartInstance("redis".to_owned())
        );
        starting.borrow_mut().push("redis".to_owned());
        assert_eq!(queue.next_step(true, &settled), QueueStep::Wait);
        starting.borrow_mut().clear();

        // The last instance has settled: every project starts together.
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartProjects(vec![project("nextjs"), project("nuxt")])
        );
        assert!(queue.is_empty());
        assert_eq!(queue.next_step(true, &settled), QueueStep::Wait);
    }

    #[test]
    fn a_failed_instance_does_not_hold_up_the_rest() {
        let mut queue = queue();
        // Every start fails at once: the instance is settled straight away.
        let settled = |_: &str| true;
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartInstance("mysql-8.4".to_owned())
        );
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartInstance("redis".to_owned())
        );
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartProjects(vec![project("nextjs"), project("nuxt")])
        );
    }

    #[test]
    fn without_instances_the_projects_start_once_the_proxy_has_settled() {
        let mut queue = StartQueue::default();
        queue.add(Vec::new(), vec![project("shop")]);
        let settled = |_: &str| true;
        assert_eq!(queue.next_step(false, &settled), QueueStep::Wait);
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartProjects(vec![project("shop")])
        );
    }

    #[test]
    fn start_or_stop_takes_a_waiting_item_out() {
        let mut queue = queue();
        assert!(queue.remove_instance("redis"));
        assert!(!queue.remove_instance("redis"), "only once");
        assert!(queue.remove_project(&project("nuxt")));
        assert!(!queue.has_project(&project("nuxt")));
        let settled = |_: &str| true;
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartInstance("mysql-8.4".to_owned())
        );
        assert_eq!(
            queue.next_step(true, &settled),
            QueueStep::StartProjects(vec![project("nextjs")])
        );
    }

    #[test]
    fn adding_again_keeps_each_name_once_and_clear_forgets_all() {
        let mut queue = queue();
        queue.add(vec!["redis".to_owned()], vec![project("nextjs")]);
        assert_eq!(queue.instances.len(), 2);
        assert_eq!(queue.projects.len(), 2);
        queue.clear();
        assert!(queue.is_empty());
        assert!(!queue.has_instance("mysql-8.4"));
        assert_eq!(queue.next_step(true, &|_: &str| true), QueueStep::Wait);
    }
}

#[cfg(test)]
mod engine_tests {
    use super::super::links::engine_tests::{
        add_instance, add_project, busy, engine, finish, install_proxy, instance_runs,
        project_index,
    };
    use super::*;
    use crate::api::{InstanceStatus, ProjectStatus};

    /// An engine with the Web proxy, two Redis instances and a project, all set to start when
    /// PenDevo opens.
    ///
    /// * `case` - names the folder of this test.
    /// * `port` - the first of the ports the test uses.
    fn opening(case: &str, port: u16) -> (Core, ProjectId) {
        let (mut core, build) = engine(case);
        install_proxy(&core);
        core.settings.proxy.start_on_open = true;
        core.settings.mailpit_start_on_open = false;
        add_instance(&mut core, &build, "redis-a", port);
        add_instance(&mut core, &build, "redis-b", port + 1);
        for entry in &mut core.instances {
            entry.instance.start_on_open = true;
        }
        let shop = add_project(&mut core, "shop", &[], port + 2);
        let index = project_index(&core, &shop);
        core.projects[index].project.behaviour.start_on_open = true;
        (core, shop)
    }

    fn instance_status(core: &mut Core, name: &str) -> InstanceStatus {
        let index = core.instance_index(name).unwrap();
        let view = core.instance_view(index);
        InstanceStatus::from_parts(view.busy.as_deref(), &view.state)
    }

    #[test]
    fn light_instances_start_before_the_heavy_ones() {
        let (mut core, build) = engine("light-first");
        add_instance(&mut core, &build, "mysql-a", 16_480);
        add_instance(&mut core, &build, "redis-a", 16_481);
        add_instance(&mut core, &build, "mysql-b", 16_482);
        add_instance(&mut core, &build, "search", 16_483);
        for entry in &mut core.instances {
            entry.instance.engine = match entry.instance.name.as_str() {
                "mysql-a" | "mysql-b" => crate::databases::instance::Engine::Mysql,
                "search" => crate::databases::instance::Engine::Meilisearch,
                _ => crate::databases::instance::Engine::Redis,
            };
        }
        let listed = vec![
            "mysql-a".to_owned(),
            "redis-a".to_owned(),
            "mysql-b".to_owned(),
            "search".to_owned(),
        ];
        assert_eq!(
            core.light_instances_first(listed),
            vec!["redis-a", "search", "mysql-a", "mysql-b"]
        );
    }

    #[test]
    fn opening_starts_the_proxy_then_each_instance_then_the_projects() {
        let (mut core, shop) = opening("order", 16_400);
        core.start_on_open();
        assert!(core.proxy.is_busy(), "the proxy starts at once");
        assert_eq!(busy(&core, "redis-a"), None, "redis-a waits for the proxy");
        // Waiting items show as Starting.
        assert_eq!(
            instance_status(&mut core, "redis-a"),
            InstanceStatus::Starting
        );
        assert_eq!(
            instance_status(&mut core, "redis-b"),
            InstanceStatus::Starting
        );
        let index = project_index(&core, &shop);
        assert_eq!(core.project_view(index).status, ProjectStatus::Starting);
        assert!(!core.projects[index].is_up());

        core.on_proxy_done(Ok(()));
        core.advance_start_queue();
        assert_eq!(busy(&core, "redis-a").as_deref(), Some("Starting"));
        assert_eq!(busy(&core, "redis-b"), None, "one instance at a time");
        core.advance_start_queue();
        assert_eq!(busy(&core, "redis-b"), None);
        assert!(core.project_queued(&shop));

        instance_runs(&mut core, "redis-a");
        core.advance_start_queue();
        assert_eq!(busy(&core, "redis-b").as_deref(), Some("Starting"));
        assert!(core.project_queued(&shop));

        // redis-b fails: the project starts all the same.
        core.on_instance_done(
            "redis-b",
            Err("Port 16401 is in use by another program.".to_owned()),
            None,
        );
        core.advance_start_queue();
        assert!(!core.project_queued(&shop));
        assert!(core.start_queue.is_empty());
        let started = core.projects[index].is_up() || core.project_view(index).error.is_some();
        assert!(started, "the project was not started");
        finish(core);
    }

    #[test]
    fn start_or_stop_of_a_waiting_item_works_at_once() {
        let (mut core, shop) = opening("user", 16_410);
        core.start_on_open();
        assert!(core.instance_queued("redis-a"));

        // Stop of a waiting instance: it does not start and shows Stopped.
        core.stop_instance("redis-b");
        assert!(!core.instance_queued("redis-b"));
        assert_eq!(busy(&core, "redis-b"), None);
        assert_eq!(
            instance_status(&mut core, "redis-b"),
            InstanceStatus::Stopped
        );

        // Start of a waiting instance: it starts now, before the proxy has settled.
        core.start_instance_by_user("redis-a");
        assert!(!core.instance_queued("redis-a"));
        assert_eq!(busy(&core, "redis-a").as_deref(), Some("Starting"));

        // Stop of a waiting project.
        core.stop_project(&shop, false);
        assert!(!core.project_queued(&shop));
        let index = project_index(&core, &shop);
        assert_eq!(core.project_view(index).status, ProjectStatus::Stopped);

        core.on_proxy_done(Ok(()));
        core.advance_start_queue();
        assert!(core.start_queue.is_empty());
        assert_eq!(busy(&core, "redis-b"), None, "a stopped item started");
        assert!(!core.projects[index].is_up(), "a stopped project started");
        finish(core);
    }

    #[test]
    fn a_waiting_project_counts_as_running_for_the_next_open() {
        let (mut core, shop) = opening("running", 16_420);
        core.start_on_open();
        core.save_running();
        let saved: Vec<String> =
            crate::settings::read_json(&core.paths.run().join(super::super::RUNNING_FILE))
                .unwrap()
                .unwrap_or_default();
        assert_eq!(saved, vec![shop.as_str().to_owned()]);
        finish(core);
    }

    #[test]
    fn closing_clears_the_queue() {
        let (mut core, shop) = opening("closing", 16_430);
        core.start_on_open();
        core.stop_all_for_exit();
        assert!(core.start_queue.is_empty());
        core.on_proxy_done(Ok(()));
        core.advance_start_queue();
        assert_eq!(busy(&core, "redis-a"), None);
        let index = project_index(&core, &shop);
        assert!(!core.projects[index].is_up());
        finish(core);
    }
}
