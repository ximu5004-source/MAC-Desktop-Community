//! Start a test worker on the named desktop before Windows initializes any
//! thread-local input services. SetThreadDesktop alone only moves one thread.
use std::{
    ffi::OsString,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
};
use windows::{
    Win32::{
        Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{StationsAndDesktops::*, Threading::*},
    },
    core::{Owned, PCWSTR, PWSTR},
};

pub(super) fn current_name() -> Option<String> {
    let mut buffer = [0u16; 128];
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId()).ok()?;
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            None,
        )
        .ok()?;
    }
    let end = buffer.iter().position(|ch| *ch == 0)?;
    String::from_utf16(&buffer[..end]).ok()
}

fn duplicate(stream: impl AsRawHandle) -> Owned<HANDLE> {
    let mut handle = HANDLE::default();
    unsafe {
        let process = GetCurrentProcess();
        DuplicateHandle(
            process,
            HANDLE(stream.as_raw_handle()),
            process,
            &mut handle,
            0,
            true,
            DUPLICATE_SAME_ACCESS,
        )
        .unwrap();
        Owned::new(handle)
    }
}

pub(super) fn run(name: &str, test: &str) {
    assert!(
        test.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
    );
    let executable = std::env::current_exe().unwrap();
    let mut arguments = OsString::from("\"");
    arguments.push(&executable);
    arguments.push(format!(
        "\" --exact {test} --ignored --nocapture --test-threads=1"
    ));
    let mut arguments: Vec<_> = arguments.encode_wide().chain([0]).collect();
    let mut desktop: Vec<_> = name.encode_utf16().chain([0]).collect();
    // Only this worker and its fixtures need the name. Do not change the
    // environment of the parent process that may be running other tests.
    let mut env = std::env::vars_os().collect::<Vec<_>>();
    env.push((super::ENV.into(), name.into()));
    env.sort_by_cached_key(|(key, _)| key.to_string_lossy().to_uppercase());
    let mut block = Vec::<u16>::new();
    for (key, value) in env {
        block.extend(
            key.encode_wide()
                .chain([b'=' as u16])
                .chain(value.encode_wide())
                .chain([0]),
        );
    }
    block.push(0);
    let input = duplicate(std::fs::File::open("NUL").unwrap());
    let output = duplicate(std::io::stdout());
    let error = duplicate(std::io::stderr());
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        dwFlags: STARTF_USESTDHANDLES,
        hStdInput: *input,
        hStdOutput: *output,
        hStdError: *error,
        ..Default::default()
    };
    let mut child = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            &windows::core::HSTRING::from(executable.as_os_str()),
            Some(PWSTR(arguments.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            Some(block.as_ptr().cast()),
            PCWSTR::null(),
            &startup,
            &mut child,
        )
        .expect("start worker on the private desktop");
        let process = Owned::new(child.hProcess);
        drop(Owned::new(child.hThread));
        let wait = WaitForSingleObject(*process, 125_000);
        if wait == WAIT_TIMEOUT {
            let _ = TerminateProcess(*process, 1);
            let _ = WaitForSingleObject(*process, 5000);
            panic!("isolated worker timed out: {test}");
        }
        assert_eq!(wait, WAIT_OBJECT_0);
        let mut status = 0;
        GetExitCodeProcess(*process, &mut status).unwrap();
        assert_eq!(status, 0, "isolated worker failed: {test}");
    }
}
