//! The core's integration tests, built as one test binary so a change in the core links one
//! exe instead of one per file (roadmap milestone 26). Each file is a module; `common` holds the
//! helpers shared by the real-server tests.
//!
//! Run one file's tests with a name filter, for example
//! `cargo test -p pendevo-core --test all real_services:: -- --ignored --nocapture`.

mod cli_support;
mod common;

mod applog;
mod command_pipe;
mod engine;
mod forbidden_api;
mod install;
mod pipe_owner;
mod real_cert_store;
mod real_cli;
mod real_config;
mod real_dns_rule;
mod real_exec;
mod real_git;
mod real_https;
mod real_instance_config;
mod real_laravel;
mod real_links;
mod real_live_reload;
mod real_live_route;
mod real_local_guards;
mod real_meilisearch;
mod real_mongodb;
mod real_mysql_listeners;
mod real_node_frameworks;
mod real_old_node;
mod real_pecl;
mod real_php_archive;
mod real_php_workers;
mod real_postgres;
mod real_proxy_port;
mod real_recycle_bin;
mod real_redirects;
mod real_services;
mod real_share;
mod real_soak;
mod real_templates;
mod real_terminal_path;
mod real_tray;
mod real_update;
mod real_update_check;
mod real_url_rewriting;
mod real_wake;
mod real_web_root_lock;
mod release_contract;
mod release_manifest;
mod release_samples;
mod terminal_window;
