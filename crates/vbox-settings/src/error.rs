// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::path::PathBuf;

use crate::version::BadVersion;
use crate::xml::XmlError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Xml(#[from] XmlError),
    #[error(transparent)]
    Version(#[from] BadVersion),
    #[error("<{element}>: {message}")]
    Invalid { element: String, message: String },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{0}")]
    Ovf(String),
    /// `<MachineEncrypted>` and no password was given.
    #[error("Config decryption of the machine {uuid} failed. Password required (password id '{key_id}')")]
    PasswordRequired { uuid: String, key_id: String },
    #[error("Config decryption of the machine {uuid} failed. Incorrect or unknown password")]
    PasswordIncorrect { uuid: String },
    #[error("{0}")]
    Crypt(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn invalid(element: &str, message: impl Into<String>) -> Error {
    Error::Invalid { element: element.to_string(), message: message.into() }
}

pub(crate) fn io_err(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.into();
    move |source| Error::Io { path, source }
}
