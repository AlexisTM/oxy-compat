// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! VirtualBox result codes and the mapping from the engine's error codes.

use oxy_client::Code;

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
    GstctlGuestError,
    PasswordIncorrect,
    InvalidArg,
    AccessDenied,
    Abort,
    Fail,
    NotImpl,
}

impl ResultCode {
    pub fn name(self) -> &'static str {
        use ResultCode::*;
        match self {
            ObjectNotFound => "VBOX_E_OBJECT_NOT_FOUND",
            InvalidVmState => "VBOX_E_INVALID_VM_STATE",
            VmError => "VBOX_E_VM_ERROR",
            FileError => "VBOX_E_FILE_ERROR",
            IprtError => "VBOX_E_IPRT_ERROR",
            InvalidObjectState => "VBOX_E_INVALID_OBJECT_STATE",
            ObjectInUse => "VBOX_E_OBJECT_IN_USE",
            NotSupported => "VBOX_E_NOT_SUPPORTED",
            XmlError => "VBOX_E_XML_ERROR",
            GstctlGuestError => "VBOX_E_GSTCTL_GUEST_ERROR",
            PasswordIncorrect => "VBOX_E_PASSWORD_INCORRECT",
            InvalidArg => "E_INVALIDARG",
            AccessDenied => "E_ACCESSDENIED",
            Abort => "E_ABORT",
            Fail => "E_FAIL",
            NotImpl => "E_NOTIMPL",
        }
    }

    pub fn hresult(self) -> u32 {
        use ResultCode::*;
        match self {
            ObjectNotFound => 0x80BB_0001,
            InvalidVmState => 0x80BB_0002,
            VmError => 0x80BB_0003,
            FileError => 0x80BB_0004,
            IprtError => 0x80BB_0005,
            InvalidObjectState => 0x80BB_0007,
            NotSupported => 0x80BB_0009,
            XmlError => 0x80BB_000A,
            ObjectInUse => 0x80BB_000C,
            PasswordIncorrect => 0x80BB_000D,
            GstctlGuestError => 0x80BB_0011,
            InvalidArg => 0x8007_0057,
            AccessDenied => 0x8007_0005,
            Abort => 0x8000_4004,
            Fail => 0x8000_4005,
            NotImpl => 0x8000_4001,
        }
    }

    /// The table in `docs/vboxmanage-mapping.md`.
    pub fn from_engine(c: Code) -> ResultCode {
        use ResultCode::*;
        match c {
            Code::NotFound => ObjectNotFound,
            Code::Conflict | Code::NeedsStop | Code::Template | Code::Interrupted => InvalidVmState,
            Code::InUse | Code::PortInUse => ObjectInUse,
            Code::Exists => FileError,
            Code::Usage | Code::InvalidSpec | Code::Ambiguous => InvalidArg,
            Code::Storage | Code::Io | Code::NoSpace | Code::ChecksumMismatch => FileError,
            Code::Runtime => VmError,
            Code::GuestUnreachable => GstctlGuestError,
            Code::PermissionDenied | Code::UnsafeHome => AccessDenied,
            Code::WrongPassword => PasswordIncorrect,
            Code::DownloadFailed | Code::BadSignature => IprtError,
            Code::Failed | Code::Timeout | Code::HostNotReady | Code::Other => Fail,
        }
    }
}

/// A failed call: what `GluePrintErrorInfo` prints.
#[derive(Debug, Clone)]
pub struct VError {
    pub code: ResultCode,
    pub message: String,
}

impl VError {
    pub fn new(code: ResultCode, message: impl Into<String>) -> VError {
        VError { code, message: message.into() }
    }
}

impl std::fmt::Display for VError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<oxy_client::Error> for VError {
    fn from(e: oxy_client::Error) -> VError {
        let mut message = e.message.clone();
        for d in &e.details {
            if !message.contains(&d.message) {
                message.push_str(&format!("; {}", d.message));
            }
        }
        if let Some(a) = e.advice() {
            message.push_str(&format!("\n{a}"));
        }
        VError { code: ResultCode::from_engine(e.code), message }
    }
}

impl From<vbox_settings::Error> for VError {
    fn from(e: vbox_settings::Error) -> VError {
        VError { code: ResultCode::XmlError, message: e.to_string() }
    }
}

pub type VResult<T> = Result<T, VError>;

pub fn not_found(m: impl Into<String>) -> VError {
    VError::new(ResultCode::ObjectNotFound, m)
}
pub fn invalid_arg(m: impl Into<String>) -> VError {
    VError::new(ResultCode::InvalidArg, m)
}
pub fn vm_state(m: impl Into<String>) -> VError {
    VError::new(ResultCode::InvalidVmState, m)
}
pub fn file_error(m: impl Into<String>) -> VError {
    VError::new(ResultCode::FileError, m)
}
pub fn not_supported(m: impl Into<String>) -> VError {
    VError::new(ResultCode::NotSupported, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_codes_map_to_result_codes() {
        assert_eq!(ResultCode::from_engine(Code::NotFound).name(), "VBOX_E_OBJECT_NOT_FOUND");
        assert_eq!(ResultCode::from_engine(Code::NeedsStop).hresult(), 0x80BB_0002);
        assert_eq!(ResultCode::from_engine(Code::WrongPassword), ResultCode::PasswordIncorrect);
        assert_eq!(ResultCode::from_engine(Code::Usage), ResultCode::InvalidArg);
    }
}
