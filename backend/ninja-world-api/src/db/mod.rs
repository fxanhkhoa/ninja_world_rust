pub mod mongo;

pub use mongo::{collections, connect_mongo, ensure_indexes, AppState};
