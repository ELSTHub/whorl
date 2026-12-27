use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::Duration;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub use tokio::net::windows::named_pipe::NamedPipeClient as Stream;
pub type AcceptedStream = NamedPipeServer;

const PREFIX: &str = r"\\.\pipe\whorl-";

pub fn endpoint(name: &str) -> PathBuf {
    PathBuf::from(format!("{PREFIX}{name}"))
}

fn validate(path: &Path) -> io::Result<()> {
    if path
        .to_str()
        .and_then(|name| name.strip_prefix(PREFIX))
        .is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
    {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a local Whorl pipe name",
        ))
    }
}

struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: pointers stored here are allocated by Windows using LocalAlloc.
        unsafe { LocalFree(self.0) };
    }
}

fn with_current_sid<T>(f: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
    let mut raw = null_mut();
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle and raw is writable.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcessToken created an owned, non-null handle on success.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut size = 0;
    // SAFETY: passing no output buffer requests the required size.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size) };
    if size < std::mem::size_of::<TOKEN_USER>() as u32 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0_usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
    // SAFETY: the writable buffer has the requested size and pointer alignment.
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful TokenUser query filled the buffer with a TOKEN_USER.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    f(user.User.Sid)
}

fn private_descriptor() -> io::Result<LocalAllocation> {
    with_current_sid(|sid| {
        let mut wide = null_mut();
        // SAFETY: sid is live during the callback and wide is writable.
        if unsafe { ConvertSidToStringSidW(sid, &mut wide) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let _allocation = LocalAllocation(wide.cast());
        // SAFETY: Windows returned a NUL-terminated UTF-16 SID string.
        let length = unsafe { (0..).find(|&index| *wide.add(index) == 0).unwrap_or(0) };
        // SAFETY: the string remains allocated for the duration of this conversion.
        let user = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(wide, length) });
        let sddl: Vec<u16> = format!("O:{user}D:P(A;;GA;;;{user})\0")
            .encode_utf16()
            .collect();
        let mut descriptor = null_mut();
        // SAFETY: sddl is NUL-terminated and descriptor is writable.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(LocalAllocation(descriptor))
    })
}

fn verify_owner(stream: &Stream) -> io::Result<()> {
    let mut owner = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: stream owns a valid pipe handle; the two output variables are writable.
    let code = unsafe {
        GetSecurityInfo(
            stream.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    let _descriptor = LocalAllocation(descriptor);
    with_current_sid(|sid| {
        // SAFETY: owner lives inside the descriptor and sid lives through this callback.
        if !owner.is_null() && unsafe { EqualSid(owner, sid) } != 0 {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unexpected pipe owner",
            ))
        }
    })
}

pub async fn connect(path: &Path) -> io::Result<Stream> {
    validate(path)?;
    for _ in 0..20 {
        match ClientOptions::new()
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(path)
        {
            Ok(stream) => {
                verify_owner(&stream)?;
                return Ok(stream);
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from_raw_os_error(ERROR_PIPE_BUSY as i32))
}

pub struct Listener {
    path: PathBuf,
    pending: NamedPipeServer,
    connected: bool,
}

impl Listener {
    pub fn bind(path: &Path) -> io::Result<Self> {
        validate(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            pending: Self::create_instance(path, true)?,
            connected: false,
        })
    }

    fn create_instance(path: &Path, first: bool) -> io::Result<NamedPipeServer> {
        let descriptor = private_descriptor()?;
        let mut security = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        // SAFETY: the security descriptor and attributes live until CreateNamedPipe returns.
        unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(
                    path,
                    (&mut security as *mut SECURITY_ATTRIBUTES).cast(),
                )
        }
    }

    pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
        if !self.connected {
            self.pending.connect().await?;
            self.connected = true;
        }
        let next = Self::create_instance(&self.path, false)?;
        self.connected = false;
        Ok(std::mem::replace(&mut self.pending, next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce,
    };

    #[tokio::test]
    async fn pipe_dacl_grants_access_to_its_current_user_only() {
        let address = endpoint(&format!("acl-test-{}", std::process::id()));
        let listener = Listener::bind(&address).unwrap();
        let mut dacl: *mut ACL = null_mut();
        let mut descriptor = null_mut();
        // SAFETY: pending is a valid pipe handle and both output pointers are writable.
        let result = unsafe {
            GetSecurityInfo(
                listener.pending.as_raw_handle(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(result, 0);
        let _descriptor = LocalAllocation(descriptor);
        assert!(!dacl.is_null());
        let mut ace = null_mut();
        // SAFETY: these pointers are owned by the returned descriptor, which is still live.
        unsafe {
            assert_eq!((*dacl).AceCount, 1);
            assert_ne!(GetAce(dacl, 0, &mut ace), 0);
            let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
            assert_eq!((*allowed).Header.AceType, 0);
            with_current_sid(|sid| {
                assert_ne!(EqualSid((&raw mut (*allowed).SidStart).cast(), sid), 0);
                Ok(())
            })
            .unwrap();
        }
    }
}
