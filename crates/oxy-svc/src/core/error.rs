// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::path::PathBuf;

/// VirtualBox result codes, so front ends can map errors to the same
/// `VBOX_E_*` / `E_*` values and messages VBoxManage prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResultCode {
    ObjectNotFound,
    InvalidVmState,
    VmError,
    FileError,
    IprtError,
    InvalidObjectState,
    ObjectInUse,
    NotSupported,
    XmlError,
    InvalidArg,
    AccessDenied,
    Abort,
    Fail,
    PasswordIncorrect,
    NotImpl,
}

impl ResultCode {
    pub fn name(self) -> &'static str {
        match self {
            ResultCode::ObjectNotFound => "VBOX_E_OBJECT_NOT_FOUND",
            ResultCode::InvalidVmState => "VBOX_E_INVALID_VM_STATE",
            ResultCode::VmError => "VBOX_E_VM_ERROR",
            ResultCode::FileError => "VBOX_E_FILE_ERROR",
            ResultCode::IprtError => "VBOX_E_IPRT_ERROR",
            ResultCode::InvalidObjectState => "VBOX_E_INVALID_OBJECT_STATE",
            ResultCode::ObjectInUse => "VBOX_E_OBJECT_IN_USE",
            ResultCode::NotSupported => "VBOX_E_NOT_SUPPORTED",
            ResultCode::XmlError => "VBOX_E_XML_ERROR",
            ResultCode::InvalidArg => "E_INVALIDARG",
            ResultCode::AccessDenied => "E_ACCESSDENIED",
            ResultCode::Abort => "E_ABORT",
            ResultCode::Fail => "E_FAIL",
            ResultCode::PasswordIncorrect => "VBOX_E_PASSWORD_INCORRECT",
            ResultCode::NotImpl => "E_NOTIMPL",
        }
    }

    /// The HRESULT value.
    pub fn hresult(self) -> u32 {
        match self {
            ResultCode::ObjectNotFound => 0x80BB_0001,
            ResultCode::InvalidVmState => 0x80BB_0002,
            ResultCode::VmError => 0x80BB_0003,
            ResultCode::FileError => 0x80BB_0004,
            ResultCode::IprtError => 0x80BB_0005,
            ResultCode::InvalidObjectState => 0x80BB_0007,
            ResultCode::ObjectInUse => 0x80BB_000C,
            ResultCode::NotSupported => 0x80BB_0009,
            ResultCode::XmlError => 0x80BB_000A,
            ResultCode::InvalidArg => 0x8007_0057,
            ResultCode::AccessDenied => 0x8007_0005,
            ResultCode::Abort => 0x8000_4004,
            ResultCode::Fail => 0x8000_4005,
            ResultCode::PasswordIncorrect => 0x80BB_000D,
            ResultCode::NotImpl => 0x8000_4001,
        }
    }
}

impl ResultCode {
    pub const ALL: [ResultCode; 15] = [
        ResultCode::ObjectNotFound,
        ResultCode::InvalidVmState,
        ResultCode::VmError,
        ResultCode::FileError,
        ResultCode::IprtError,
        ResultCode::InvalidObjectState,
        ResultCode::ObjectInUse,
        ResultCode::NotSupported,
        ResultCode::XmlError,
        ResultCode::InvalidArg,
        ResultCode::AccessDenied,
        ResultCode::Abort,
        ResultCode::Fail,
        ResultCode::PasswordIncorrect,
        ResultCode::NotImpl,
    ];

    pub fn from_name(n: &str) -> ResultCode {
        ResultCode::ALL.iter().copied().find(|c| c.name() == n).unwrap_or(ResultCode::Fail)
    }
}

impl From<vbox_cli::api::VError> for Error {
    fn from(e: vbox_cli::api::VError) -> Self {
        api(ResultCode::from_name(e.code.name()), e.message)
    }
}

impl From<oxy_client::Error> for Error {
    fn from(e: oxy_client::Error) -> Self {
        vbox_cli::api::VError::from(e).into()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A VirtualBox style failure with its result code.
    #[error("{message}")]
    Api { code: ResultCode, message: String },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error(transparent)]
    Settings(#[from] vbox_settings::Error),
    #[error(transparent)]
    Validation(#[from] vbox_model::ValidationError),
    #[error("operation cancelled")]
    Cancelled,
}

impl Error {
    pub fn code(&self) -> ResultCode {
        match self {
            Error::Api { code, .. } => *code,
            Error::Io { .. } => ResultCode::FileError,
            Error::Settings(_) => ResultCode::XmlError,
            Error::Validation(_) => ResultCode::InvalidArg,
            Error::Cancelled => ResultCode::Abort,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn api(code: ResultCode, message: impl Into<String>) -> Error {
    Error::Api { code, message: message.into() }
}

pub fn not_found(message: impl Into<String>) -> Error {
    api(ResultCode::ObjectNotFound, message)
}

pub fn invalid_arg(message: impl Into<String>) -> Error {
    api(ResultCode::InvalidArg, message)
}

pub fn bad_state(message: impl Into<String>) -> Error {
    api(ResultCode::InvalidObjectState, message)
}

pub fn vm_state(message: impl Into<String>) -> Error {
    api(ResultCode::InvalidVmState, message)
}

pub fn in_use(message: impl Into<String>) -> Error {
    api(ResultCode::ObjectInUse, message)
}

pub fn file_error(message: impl Into<String>) -> Error {
    api(ResultCode::FileError, message)
}

pub fn io_err(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.into();
    move |source| Error::Io { path, source }
}
