//! What a process group is on Unix: a program on Windows with everything it started.

use std::{
    io::{Error, Result},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr,
};

use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};

pub(crate) struct Job(OwnedHandle);

impl Job {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: a job without a name and with the usual rights. Its handle is handed over once.
        unsafe {
            let raw = CreateJobObjectW(ptr::null(), ptr::null());
            if raw.is_null() { Err(Error::last_os_error()) } else { Ok(Self(OwnedHandle::from_raw_handle(raw))) }
        }
    }

    pub(crate) fn take(&self, child: &Child) -> Result<()> {
        // SAFETY: both handles are open.
        match unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) } {
            0 => Err(Error::last_os_error()),
            _ => Ok(()),
        }
    }

    pub(crate) fn stop(&self) {
        // SAFETY: the handle is open, and the job has only what we started.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}
