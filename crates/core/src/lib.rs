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
pub use directory::{Brand, BrandDomain, Certification, Directory, DirectoryError};
pub use inbox::{
    Contact, ConversationKey, ConversationView, Inbox, Kind, LinkError, Preferences, Settings,
};
pub use link::{
    AccountInfo, Command, ConnectError, Event, Outgoing, OutgoingFile, Password, RememberedBox,
    Security, Server, Status, UNDO_SECONDS,
};
pub use message::{Attachment, AuthStatus, Delivery, Direction, Link, MediaKind, Message, Origin};
pub use provider::{Access, OAuth, Provider};
