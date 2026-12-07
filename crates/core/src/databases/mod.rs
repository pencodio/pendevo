//! Database instances, their databases and users (spec: "Databases and services
//! (independent)", screens 2.1 to 2.7).
//!
//! Instances are stored in `<data>\instances.json`; each has its own data folder
//! `<data>\databases\<instance>`. Passwords are kept encrypted with Windows DPAPI.

pub mod admin;
pub mod backup;
pub mod config;
pub mod connection;
pub mod create;
pub mod import;
pub mod import_user;
pub mod instance;
pub mod mongodb;
pub mod postgres;
pub mod safety;
pub mod secret;
pub mod tools;
