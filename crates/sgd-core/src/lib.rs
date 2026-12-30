//! Núcleo de los complementos del SGD, común a Windows, macOS y Android.
//!
//! La web abre un enlace `Tramitedoc:`; [`Launch`] lo interpreta y [`Session`] se conecta al servidor, recibe las
//! órdenes y las cumple. Lo propio de cada sistema (abrir un archivo, firmar) lo pone quien implementa [`Host`].

mod error;
mod folder;
mod launch;
mod message;
mod name;
mod session;
mod socket;
mod transfer;

pub use error::Error;
pub use folder::Folder;
pub use launch::{GOVERNMENT, Launch, SCHEME, SITES, Site};
pub use message::SignKind;
pub use name::{DocumentName, Numbering};
pub use session::{Computer, Host, Session, SignRequest, Stopper};
pub use transfer::{Activity, agent};
