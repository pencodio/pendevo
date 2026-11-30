//! Database instances, their databases and users (spec: "Databases and services
//! (independent)", screens 2.1 to 2.7).
//!
//! Instances are stored in `<data>\instances.json`; each has its own data folder
//! `<data>\data\<instance>`. Passwords are kept encrypted with Windows DPAPI.

pub mod admin;
pub mod instance;
pub mod secret;
