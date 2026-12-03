//! A tiny external keyer for the tests of the bring-your-own-keyer hook (see `keyer.rs`): reads
//! frames on stdin, makes green transparent, writes them to stdout.

use std::io::{Read, Write};

fn main() {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    loop {
        let mut head = [0u8; 12];
        if stdin.read_exact(&mut head).is_err() || &head[..4] != b"SEKY" {
            return;
        }
        let w = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let h = u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as usize;
        let mut px = vec![0u8; w * h * 4];
        if stdin.read_exact(&mut px).is_err() {
            return;
        }
        for p in px.as_chunks_mut::<4>().0 {
            if i32::from(p[1]) - i32::from(p[0]).max(i32::from(p[2])) > 60 {
                p[3] = 0;
            }
        }
        if stdout.write_all(&px).and_then(|()| stdout.flush()).is_err() {
            return;
        }
    }
}
