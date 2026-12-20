//! Règles de Mail Dowze : qui parle, dans quelle conversation, et avec quelle confiance.
//! Aucun accès réseau ni disque ici : la même logique sert à l'app native et à la PWA.

pub mod address;
pub mod directory;
pub mod inbox;
pub mod link;
pub mod message;
pub mod provider;
pub mod sample;

pub use address::{Address, AddressError};
pub use directory::{Brand, BrandDomain, Certification, Directory};
pub use inbox::{Contact, ConversationKey, ConversationView, Inbox, Kind, LinkError, Preferences};
pub use link::{Command, ConnectError, Event, Password, Security, Server, Status};
pub use message::{Attachment, AuthStatus, Direction, Link, MediaKind, Message, Origin};
pub use provider::{Access, Provider};
