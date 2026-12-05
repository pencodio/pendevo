// 2.1, 2.1s: the connection details behind Copy URL, Copy .env and the connection box.

//! Connection details of a database: which user connects, and the URL and `.env` lines a
//! project puts in its config. They live in the core, so the `pendevo db create` command
//! prints the same lines as Copy .env.

pub use pendevo_core::databases::connection::{
    Login, covers, env_lines, login_for, meilisearch_env_lines, url,
};
