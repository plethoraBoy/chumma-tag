//! Wire contracts shared by the mobile app, the admin app and every backend
//! service. Changing a type here is an API change.

pub mod admin;
pub mod chat;
pub mod discovery;
pub mod identity;
pub mod matching;
pub mod notifications;
pub mod profile;
pub mod safety;

pub use admin::*;
pub use chat::*;
pub use discovery::*;
pub use identity::*;
pub use matching::*;
pub use notifications::*;
pub use profile::*;
pub use safety::*;
