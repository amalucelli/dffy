//! Benchmark loops that `cargo xtask perf` can count the instructions of
//! while one process runs the whole suite, so the suite's setup is made once
//! rather than once per benchmark.
//!
//! With `DFFY_BENCH_COUNTER` naming a socket, each benchmark first asks it how
//! many iterations to run, marks where they start and end, and asks again
//! until the answer is 0; the counter's owner reads its instruction counter
//! at each mark. Then divan runs the benchmark as it would without. The
//! protocol, one byte a message from here and the answer to each:
//!
//! - `N`: how many iterations next, a little-endian `u32`; 0 when done.
//! - `S` and `E`: the counted part starts or ends; answered with one byte
//!   once the counter is read.
//!
//! Benchmark files share this one with `#[path]`; it isn't a benchmark of
//! its own.

use std::cell::RefCell;
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;

use divan::Bencher;

thread_local! {
    static COUNTER: RefCell<Option<UnixStream>> = RefCell::new(
        std::env::var_os("DFFY_BENCH_COUNTER")
            .map(|path| UnixStream::connect(path).expect("DFFY_BENCH_COUNTER is a socket that listens")),
    );
}

/// Sends `message` and reads `N` bytes of answer.
fn say<const N: usize>(message: u8) -> Option<[u8; N]> {
    COUNTER.with_borrow_mut(|stream| {
        let stream = stream.as_mut()?;
        let mut answer = [0; N];
        stream
            .write_all(&[message])
            .and_then(|()| stream.read_exact(&mut answer))
            .expect("DFFY_BENCH_COUNTER answers until the process ends");
        Some(answer)
    })
}

/// The iterations to count next; none when nothing counts or it's done.
fn next() -> Option<u32> {
    say::<4>(b'N').map(u32::from_le_bytes).filter(|&n| n > 0)
}

/// `bencher.bench_local(f)`, after the iterations the counter asks for.
pub(crate) fn local<O>(bencher: Bencher, mut f: impl FnMut() -> O) {
    while let Some(n) = next() {
        say::<1>(b'S');
        for _ in 0..n {
            divan::black_box(f());
        }
        say::<1>(b'E');
    }
    bencher.bench_local(f);
}

/// `bencher.with_inputs(input).bench_local_values(f)`, after the iterations
/// the counter asks for: as divan times it, each input is made, and each
/// output dropped, outside what counts.
pub(crate) fn values<I, O>(
    bencher: Bencher,
    mut input: impl FnMut() -> I,
    mut f: impl FnMut(I) -> O,
) {
    while let Some(n) = next() {
        for _ in 0..n {
            let input = input();
            say::<1>(b'S');
            let output = divan::black_box(f(input));
            say::<1>(b'E');
            drop(output);
        }
    }
    bencher.with_inputs(input).bench_local_values(f);
}
