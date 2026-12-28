//! The program only looks at games from the outside. This test finds calls of the system that
//! would change that, before they get into a release.
use std::path::Path;

const NEVER: &[&str] = &[
    "ReadProcessMemory",
    "WriteProcessMemory",
    "VirtualAllocEx",
    "VirtualProtectEx",
    "CreateRemoteThread",
    "NtCreateThreadEx",
    "QueueUserAPC",
    "SetWindowsHookEx",
    "SetWinEventHook",
    "SendInput",
    "keybd_event",
    "mouse_event",
    "AttachThreadInput",
    "DebugActiveProcess",
    "SeDebugPrivilege",
    "PROCESS_ALL_ACCESS",
    "PROCESS_VM_",
    "PROCESS_CREATE_THREAD",
    "process_vm_readv",
    "process_vm_writev",
    "ptrace(",
    "LD_PRELOAD",
    "}/maps",
    "}/mem\"",
];

fn look(folder: &Path, found: &mut Vec<String>, files: &mut usize) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_none_or(|n| n != "target") {
                look(&path, found, files);
            }
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("calls.rs") {
            *files += 1;
            let code = std::fs::read_to_string(&path).unwrap();
            for (i, line) in code.lines().enumerate() {
                for name in NEVER.iter().filter(|n| line.contains(**n)) {
                    found.push(format!("{}:{}: {name}", path.display(), i + 1));
                }
            }
        }
    }
}

#[test]
fn games_are_only_looked_at_from_the_outside() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (mut found, mut files) = (Vec::new(), 0);
    for folder in ["apps", "crates"] {
        look(&root.join(folder), &mut found, &mut files);
    }
    assert!(files > 100, "{files}");
    assert!(found.is_empty(), "{found:#?}");
}
