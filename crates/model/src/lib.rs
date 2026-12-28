//! Modelo de escenas y proyectos.
//!
//! Aquí no hay nada de multimedia ni de interfaz: solo datos, reglas de
//! validación, el formato de intercambio JSON y la persistencia en disco. El
//! motor recibe un [`Project`] completo y se encarga de que la realidad se le
//! parezca.

pub mod exchange;
mod id;
mod layout;
mod project;
mod store;
mod validate;

pub use id::{InputId, SceneId, SourceId};
pub use layout::{Placement, adapt_to_canvas};
pub use project::*;
pub use store::{LoadOutcome, ProjectStore, StoreError, write_atomic};
pub use validate::{
    ModelError, limits, page_address, page_label, page_secrets, validate_image_path, validate_name, validate_page_url,
    validate_project,
};
