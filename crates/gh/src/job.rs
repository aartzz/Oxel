//! What a process group is on Unix: a program on Windows with everything it started.

use std::{
    io::{Error, Result},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr,
};

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};

pub(crate) struct Job(OwnedHandle);

impl Job {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: a job without a name and with the usual rights. Its handle is handed over once.
        unsafe {
            let raw = CreateJobObjectW(ptr::null(), ptr::null());
            if raw.is_null() {
                return Err(Error::last_os_error());
            }
            let job = Self(OwnedHandle::from_raw_handle(raw));
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            Ok(job)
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
