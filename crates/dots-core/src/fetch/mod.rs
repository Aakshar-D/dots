pub mod github;
pub mod link;

pub use github::{GitHub, Resolved};
pub use link::{parse_link, LinkAt, RepoLink};
