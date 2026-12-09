//! Windows Job Object that owns a session's whole process tree.

use std::io;
use std::mem::size_of;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

/// A job object with `KILL_ON_JOB_CLOSE`: dropping it kills every process still inside.
pub struct Job(HANDLE);

// SAFETY: a job object HANDLE is a process-wide kernel handle; the Win32 job APIs used here are
// thread-safe, and the handle is only closed in `Drop` (which needs exclusive ownership).
unsafe impl Send for Job {}
// SAFETY: see above; all methods take `&self` and only call thread-safe kernel APIs.
unsafe impl Sync for Job {}

impl Job {
    /// Creates an unnamed job configured to kill its processes when the last handle closes.
    pub fn new() -> io::Result<Self> {
        // SAFETY: null attributes/name are allowed and create an anonymous job.
        let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Job(h);
        // SAFETY: zeroed is a valid bit pattern for this plain-data struct.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `info` is a valid struct of the size passed, matching the info class.
        let ok = unsafe {
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Adds the process with this id (and so its future children) to the job.
    pub fn assign_pid(&self, pid: u32) -> io::Result<()> {
        // SAFETY: plain OpenProcess call; the returned handle is closed below.
        let proc = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        if proc.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both handles are valid; `proc` is closed right after.
        let ok = unsafe { AssignProcessToJobObject(self.0, proc) };
        let err = io::Error::last_os_error();
        // SAFETY: `proc` was opened above and is not used afterwards.
        unsafe { CloseHandle(proc) };
        if ok == 0 {
            return Err(err);
        }
        Ok(())
    }

    /// Terminates every process in the job.
    pub fn terminate(&self, exit_code: u32) {
        // SAFETY: valid job handle. Failure (e.g. already empty) is not actionable.
        unsafe { TerminateJobObject(self.0, exit_code) };
    }

    /// Number of processes currently alive in the job.
    pub fn active_processes(&self) -> u32 {
        // SAFETY: zeroed is valid for this plain-data struct.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `info` matches the queried class and the size passed.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                std::ptr::from_mut(&mut info).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            0
        } else {
            info.ActiveProcesses
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: we own the handle; closing it triggers KILL_ON_JOB_CLOSE.
        unsafe { CloseHandle(self.0) };
    }
}
