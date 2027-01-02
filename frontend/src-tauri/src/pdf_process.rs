use std::io::{Read as _, Write as _};
use std::os::windows::io::AsRawHandle as _;
use std::process::{Child, Command, Stdio};

use document_words::pdf;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_NOGPFAULTERRORBOX};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};

pub const ARGUMENT: &str = "--read-pdf";
const MAX_MEMORY: usize = 2 << 30;
const STACK: usize = 64 << 20;

type Answer = Result<(String, Vec<usize>), String>;

pub fn text(bytes: &[u8], max_chars: usize) -> Result<pdf::PdfText, String> {
    let exe = std::env::current_exe().map_err(|error| failed(&error))?;
    let mut command = Command::new(exe);
    command.arg(ARGUMENT).arg(max_chars.to_string());
    ask(command, bytes)
}

fn ask(mut command: Command, bytes: &[u8]) -> Result<pdf::PdfText, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed(&error))?;
    let _job = Job::holding(&child).map_err(|error| {
        let _ = child.kill();
        failed(&error)
    })?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(bytes);
    }
    let output = child.wait_with_output().map_err(|error| failed(&error))?;
    let answer: Answer = serde_json::from_slice(&output.stdout).map_err(|_| {
        shared::log_error!("The PDF reader ended without an answer: {}", output.status);
        pdf::broken()
    })?;
    answer.map(|(text, unread)| pdf::PdfText { text, unread })
}

fn failed(error: &dyn std::fmt::Display) -> String {
    format!("PDF を読む処理を始められませんでした: {error}")
}

pub fn run_if_requested() -> bool {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() != Some(ARGUMENT) {
        return false;
    }
    let max_chars = arguments.next().and_then(|value| value.parse().ok());
    // SAFETY: このプロセスのエラー表示の設定だけを変える
    unsafe { SetErrorMode(SEM_NOGPFAULTERRORBOX) };
    if let Some(max_chars) = max_chars {
        answer(max_chars);
    }
    true
}

fn answer(max_chars: usize) {
    let mut bytes = Vec::new();
    if std::io::stdin().read_to_end(&mut bytes).is_err() {
        return;
    }
    let reader = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || pdf::text(bytes, max_chars));
    let Ok(Ok(result)) = reader.map(std::thread::JoinHandle::join) else {
        return;
    };
    let answer: Answer = result.map(|pdf| (pdf.text, pdf.unread));
    if let Ok(json) = serde_json::to_vec(&answer) {
        let _ = std::io::stdout().write_all(&json);
    }
}

struct Job(HANDLE);

impl Job {
    fn holding(child: &Child) -> windows::core::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        limits.ProcessMemoryLimit = MAX_MEMORY;
        let size = u32::try_from(size_of_val(&limits)).unwrap_or_default();
        // SAFETY: `limits` は呼び出しの間有効で、`size` はその大きさ。子のハンドルは `child` が持っている
        unsafe {
            let job = Self(CreateJobObjectW(None, None)?);
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size,
            )?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: このジョブだけが持つハンドルで、ここで一度だけ閉じる
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_that_dies_is_reported_as_an_unreadable_pdf() {
        let mut command = Command::new("cmd.exe");
        command.args(["/c", "exit 1"]);
        let bytes = vec![0; 1 << 20];
        assert_eq!(ask(command, &bytes).unwrap_err(), pdf::broken());
    }

    #[test]
    fn the_reader_ends_when_the_job_is_closed() {
        let mut child = Command::new("cmd.exe")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let job = Job::holding(&child).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        drop(job);
        child.wait().unwrap();
        drop(input);
    }
}
