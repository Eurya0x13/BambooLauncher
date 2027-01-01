//! One partial read or write on the test thread, without changing filesystem capacity or modes.
use std::{
    cell::{Cell, RefCell},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};

thread_local! {
    static NEXT: RefCell<Option<(PathBuf, Fault)>> = const { RefCell::new(None) };
}

struct Fault {
    kind: ErrorKind,
    remaining: usize,
    fired: Rc<Cell<bool>>,
}

struct Reset;

impl Drop for Reset {
    fn drop(&mut self) {
        NEXT.set(None);
    }
}

fn inject<T>(path: &Path, after: usize, kind: ErrorKind, run: impl FnOnce() -> T) -> T {
    let fired = Rc::new(Cell::new(false));
    let fault = Fault {
        kind,
        remaining: after,
        fired: fired.clone(),
    };
    assert!(NEXT.replace(Some((path.to_owned(), fault))).is_none());
    let _reset = Reset;
    let result = run();
    assert!(fired.get(), "fault not reached at {}", path.display());
    result
}

pub fn fail_write<T>(path: &Path, after: usize, run: impl FnOnce() -> T) -> T {
    inject(path, after, ErrorKind::StorageFull, run)
}

pub fn fail_read<T>(path: &Path, after: usize, run: impl FnOnce() -> T) -> T {
    inject(path, after, ErrorKind::PermissionDenied, run)
}

struct Stream<T> {
    inner: T,
    fault: Option<Fault>,
}

impl<T> Stream<T> {
    fn new(path: &Path, inner: T, kind: ErrorKind) -> Self {
        let fault = NEXT.with_borrow_mut(|next| {
            next.take_if(|(suffix, fault)| fault.kind == kind && path.ends_with(suffix))
                .map(|(_, fault)| fault)
        });
        Self { inner, fault }
    }

    fn transfer(
        &mut self,
        len: usize,
        op: impl FnOnce(&mut T, usize) -> io::Result<usize>,
    ) -> io::Result<usize> {
        let Some(fault) = &mut self.fault else {
            return op(&mut self.inner, len);
        };
        if len != 0 && fault.remaining == 0 {
            fault.fired.set(true);
            return Err(fault.kind.into());
        }

        let n = op(&mut self.inner, len.min(fault.remaining))?;
        fault.remaining -= n;
        Ok(n)
    }
}

pub fn reader<T: Read>(path: &Path, input: T) -> impl Read + use<T> {
    Stream::new(path, input, ErrorKind::PermissionDenied)
}

impl<T: Read> Read for Stream<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.transfer(buf.len(), |input, n| input.read(&mut buf[..n]))
    }
}

pub fn writer<T: Write>(path: &Path, output: T) -> impl Write + use<T> {
    Stream::new(path, output, ErrorKind::StorageFull)
}

impl<T: Write> Write for Stream<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.transfer(buf.len(), |output, n| output.write(&buf[..n]))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
