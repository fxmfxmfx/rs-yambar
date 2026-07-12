use thiserror::Error;

#[derive(Debug, Error)]
pub enum BarError {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("template error: {0}")]
    Template(String),
    #[error("module error: {0}")]
    Module(String),
}

pub type Result<T> = std::result::Result<T, BarError>;
