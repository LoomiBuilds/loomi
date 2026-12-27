//! The `sealed` crate locks a message so that nobody can read it without the key, and nobody can change
//! it without being noticed. It is ChaCha20 with Poly1305 (Bernstein, 2005 and 2008), put together as
//! in RFC 8439. WireGuard and most of the web use it too.
//!
//! ChaCha20 was here already, see `password`. I wrote the rest from the RFC, because there is no
//! library for it here, and checked it against the answers in there. That shows that it is correct, but
//! not that it is careful: nobody has looked at whether how long it takes could tell something.

use password::chacha20;

/// How much longer a message gets.
pub const TAG_BYTES: usize = 16;

const LOW: u64 = (1 << 26) - 1;

/// A number for a message that nobody can work out for another one without the key. Never use a key for
/// two messages.
///
/// The message is read as numbers of 16 bytes, which are the factors of one long sum. It is worked
/// out modulo 2^130 - 5, in five parts of 26 bits, so that nothing gets too big for a u64.
pub fn poly1305(key: &[u8; 32], message: &[u8]) -> [u8; TAG_BYTES] {
    let read = |bytes: &[u8]| {
        let mut number = [0; 16];
        number[..bytes.len()].copy_from_slice(bytes);
        u128::from_le_bytes(number)
    };
    let parts = |number: u128| {
        let part = |i: u32| (number >> (26 * i)) as u64 & LOW;
        [part(0), part(1), part(2), part(3), part(4)]
    };
    // The RFC says which bits of the key have to be zero here.
    let r = parts(read(&key[..16]) & 0x0fff_fffc_0fff_fffc_0fff_fffc_0fff_ffff);
    let mut sum = [0u64; 5];
    for block in message.chunks(16) {
        let mut number = parts(read(block));
        // One more bit after the end, so that zeros at the end make a difference.
        let end = block.len() as u32 * 8;
        number[(end / 26) as usize] |= 1 << (end % 26);
        for (part, more) in sum.iter_mut().zip(&number) {
            *part += more;
        }
        let mut product = [0u64; 5];
        for (i, a) in sum.iter().enumerate() {
            for (j, b) in r.iter().enumerate() {
                // What goes over 2^130 comes back in at the bottom, five times.
                let times = if i + j >= 5 { 5 } else { 1 };
                product[(i + j) % 5] += a * b * times;
            }
        }
        sum = product;
        carry(&mut sum);
    }
    carry(&mut sum);
    carry(&mut sum);
    // It can still be a little more than 2^130 - 5. Then that has to come off. Adding 5 shows it, because
    // the bit above all others gets set.
    let mut more = sum;
    more[0] += 5;
    for i in 0..4 {
        more[i + 1] += more[i] >> 26;
        more[i] &= LOW;
    }
    // All ones or all zeros, so that both ways take as long.
    let is_over = 0u64.wrapping_sub(more[4] >> 26);
    more[4] &= LOW;
    let mut whole = 0u128;
    for i in 0..5 {
        let part = more[i] & is_over | sum[i] & !is_over;
        whole |= u128::from(part) << (26 * i as u32);
    }
    whole.wrapping_add(read(&key[16..])).to_le_bytes()
}

/// Bring every part back to about 26 bits.
fn carry(sum: &mut [u64; 5]) {
    for i in 0..4 {
        sum[i + 1] += sum[i] >> 26;
        sum[i] &= LOW;
    }
    sum[0] += (sum[4] >> 26) * 5;
    sum[4] &= LOW;
    // What just came back in can be more than fits there.
    sum[1] += sum[0] >> 26;
    sum[0] &= LOW;
}

/// The tag for what is locked and for what goes beside it in the open.
fn tag(key: &[u8; 32], nonce: &[u8; 12], beside: &[u8], locked: &[u8]) -> [u8; TAG_BYTES] {
    // The first bytes of the stream are the key for this one message.
    let mut once = [0; 32];
    chacha20(key, 0, nonce, &mut once);
    let mut all = Vec::with_capacity(beside.len() + locked.len() + 48);
    for part in &[beside, locked] {
        all.extend_from_slice(part);
        all.resize((all.len() + 15) / 16 * 16, 0);
    }
    all.extend_from_slice(&(beside.len() as u64).to_le_bytes());
    all.extend_from_slice(&(locked.len() as u64).to_le_bytes());
    poly1305(&once, &all)
}

/// Lock `data`. Whoever opens it needs the same `beside`, which isn't hidden and isn't in the result.
/// Never use a key and nonce for two things.
pub fn seal(key: &[u8; 32], nonce: &[u8; 12], beside: &[u8], data: &[u8]) -> Vec<u8> {
    let mut locked = data.to_vec();
    chacha20(key, 1, nonce, &mut locked);
    let tag = tag(key, nonce, beside, &locked);
    locked.extend_from_slice(&tag);
    locked
}

/// What was locked. None if any of it isn't as it was.
pub fn open(key: &[u8; 32], nonce: &[u8; 12], beside: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let (locked, end) = sealed.split_at(sealed.len().checked_sub(TAG_BYTES)?);
    let tag = tag(key, nonce, beside, locked);
    // Look at all of it, so that the time doesn't say how much of a guess was right.
    if tag.iter().zip(end).fold(0, |wrong, (a, b)| wrong | (a ^ b)) != 0 {
        return None;
    }
    let mut data = locked.to_vec();
    chacha20(key, 1, nonce, &mut data);
    Some(data)
}
