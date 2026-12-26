//! The `range_proof` crate provides a proof that a hidden amount is between 0 and 2^64 - 1.
//!
//! These are Bulletproofs (Bünz, Bootle, Boneh, Poelstra, Wuille and Maxwell, 2018), which
//! Monero used for its hidden amounts too. This is my own version from what I know of the paper,
//! for one amount at a time, and nobody who knows this field has checked it.
//!
//! Write the amount as 64 bits a, and let b be a - 1. If every a * b is zero, all of them are
//! really bits, and if they add up with weights 1, 2, 4 and so on, they are the amount. Random
//! challenges y and z press all of that into one equation: the inner product of two lists l
//! and r is a known number. The lists are blinded, so they don't give the bits away.
//!
//! The lists would be long to send. So they are folded in half with another random number,
//! six times, until one number of each is left. Each fold costs two points. In all a proof is
//! under 700 bytes. The version before this one had a proof for every bit, and took 8 KB.
//!
//! The challenges are hashes of everything before them (Fiat and Shamir, 1986), starting with
//! the hidden amount itself. Leaving something out of such a hash has broken real systems.
//!
//! Checking a proof means adding up points until nothing is left. Most of those are the same 128
//! for every proof, so many proofs can be checked in one sum. The paper has this too. Each proof
//! counts a different number of times in there, and those numbers depend on all the proofs, so
//! nobody can make two bad ones that cancel out, except by luck that never comes. The answer is
//! only about all of them together. If it is no, each has to be checked alone to find the bad one.

use commitment::{blinding_base, Blinding, Commitment};
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::{RistrettoPoint, VartimeRistrettoPrecomputation};
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::{Identity, MultiscalarMul, VartimePrecomputedMultiscalarMul};
use one_time_address::point;
use sha2::{Digest, Sha512};
use std::iter::once;
use std::sync::OnceLock;

const BITS: usize = 64;

/// 64 can be folded in half this many times.
const FOLDS: usize = 6;

/// A point or a number, as it is sent.
type Part = [u8; 32];

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct RangeProof {
    /// The bits and what blinds them.
    bits: Part,
    blinds: Part,
    /// The two parts of the equation that depend on the blinds.
    middle: Part,
    last: Part,
    /// The inner product of l and r, and the blindings that go with it and with the lists.
    product: Part,
    product_blinding: Part,
    lists_blinding: Part,
    /// What is left of l and r after folding.
    left: Part,
    right: Part,
    folds: Vec<(Part, Part)>,
}

/// Points that nobody knows a relation between: two for each bit. They are hashed from a label.
struct Bases {
    left: Vec<RistrettoPoint>,
    right: Vec<RistrettoPoint>,
    /// Multiples of all of them, first left and then right, worked out ahead of time. Every
    /// proof uses the same bases, so this saves doing it again for each. Only for numbers that
    /// don't have to stay secret, because the time it takes depends on them.
    table: VartimeRistrettoPrecomputation,
}

/// Making them is slow, and they are always the same.
fn bases() -> &'static Bases {
    static BASES: OnceLock<Bases> = OnceLock::new();
    BASES.get_or_init(|| {
        let make = |label: &[u8]| {
            let base = |i| {
                let mut hasher = Sha512::default();
                hasher.input(label);
                hasher.input(&[i as u8]);
                let mut bytes = [0u8; 64];
                bytes.copy_from_slice(&hasher.result());
                RistrettoPoint::from_uniform_bytes(&bytes)
            };
            (0..BITS).map(base).collect()
        };
        let left: Vec<_> = make(b"loomi range proof left base");
        let right: Vec<_> = make(b"loomi range proof right base");
        let table = VartimeRistrettoPrecomputation::new(left.iter().chain(&right));
        Bases { left, right, table }
    })
}

/// What has to add up to nothing if a proof is right: a number for each point.
struct Sum {
    /// First the left bases, then the right ones.
    for_bases: Vec<Scalar>,
    /// For the two points that amounts are hidden with.
    for_both: [Scalar; 2],
    numbers: Vec<Scalar>,
    points: Vec<RistrettoPoint>,
    /// Depends on everything in the proof.
    seed: [u8; 64],
}

impl Sum {
    /// Is it nothing? The numbers aren't secret, and how long this takes depends on them.
    fn is_zero(&self) -> bool {
        let numbers = self.for_both.iter().chain(&self.numbers);
        let both = [RISTRETTO_BASEPOINT_POINT, blinding_base()];
        let points = both.iter().chain(&self.points);
        let table = &bases().table;
        let total = table.vartime_mixed_multiscalar_mul(&self.for_bases, numbers, points);
        total == RistrettoPoint::identity()
    }

    /// Add up some of these, each multiplied with a number that depends on all of them.
    fn combine(sums: Vec<Sum>) -> Sum {
        let mut transcript = Transcript([0; 64]);
        transcript.add(b"loomi many bulletproofs");
        sums.iter().for_each(|sum| transcript.add(&sum.seed));
        let mut all = Sum {
            for_bases: vec![Scalar::ZERO; 2 * BITS],
            for_both: [Scalar::ZERO; 2],
            numbers: vec![],
            points: vec![],
            seed: transcript.0,
        };
        for sum in sums {
            let weight = transcript.challenge(&[]);
            for (total, number) in all.for_bases.iter_mut().zip(&sum.for_bases) {
                *total += weight * number;
            }
            for (total, number) in all.for_both.iter_mut().zip(&sum.for_both) {
                *total += weight * number;
            }
            all.numbers.extend(sum.numbers.iter().map(|number| weight * number));
            all.points.extend(sum.points);
        }
        all
    }
}

/// Everything that was said so far, in one hash. Both sides build it, and get the same numbers.
struct Transcript([u8; 64]);

impl Transcript {
    fn new(whole: &Commitment) -> Self {
        let mut transcript = Transcript([0; 64]);
        transcript.add(b"loomi bulletproof, 64 bits");
        transcript.add(&whole.0);
        transcript
    }

    fn add(&mut self, bytes: &[u8]) {
        let mut hasher = Sha512::default();
        hasher.input(&self.0);
        hasher.input(bytes);
        self.0.copy_from_slice(&hasher.result());
    }

    /// Add these, and draw a number that depends on them and on all that came before.
    fn challenge(&mut self, parts: &[&Part]) -> Scalar {
        parts.iter().for_each(|part| self.add(&part[..]));
        self.add(b"challenge");
        Scalar::from_bytes_mod_order_wide(&self.0)
    }
}

impl RangeProof {
    /// Prove the range of `Commitment::new(tokens, blinding)`.
    pub fn new(tokens: u64, blinding: &Blinding) -> Self {
        let base = blinding_base();
        let mut transcript = Transcript::new(&Commitment::new(tokens, blinding));

        // Hide the bits, and hide a random list for each side that will cover them.
        let ones: Vec<Scalar> = (0..BITS).map(|i| Scalar::from((tokens >> i) & 1)).collect();
        let less: Vec<Scalar> = ones.iter().map(|bit| bit - Scalar::ONE).collect();
        let cover_left: Vec<Scalar> = (0..BITS).map(|_| random()).collect();
        let cover_right: Vec<Scalar> = (0..BITS).map(|_| random()).collect();
        let (bits_blinding, blinds_blinding) = (random(), random());
        let bits = hide_lists(&base, &bits_blinding, &ones, &less);
        let blinds = hide_lists(&base, &blinds_blinding, &cover_left, &cover_right);
        let y = transcript.challenge(&[&bits, &blinds]);
        let z = transcript.challenge(&[]);

        // l = ones - z + cover_left * x, and r = y^i * (less + z + cover_right * x) + z^2 * 2^i.
        // Their inner product is a number, plus something times x, plus something times x^2.
        let (powers, twos) = (powers(y), powers(Scalar::from(2u64)));
        let l0: Vec<Scalar> = ones.iter().map(|bit| bit - z).collect();
        let r0: Vec<Scalar> =
            (0..BITS).map(|i| powers[i] * (less[i] + z) + z * z * twos[i]).collect();
        let r1: Vec<Scalar> = (0..BITS).map(|i| powers[i] * cover_right[i]).collect();
        let (middle_blinding, last_blinding) = (random(), random());
        let hide = |number: Scalar, blinding: Scalar| {
            encode(RISTRETTO_BASEPOINT_POINT * number + base * blinding)
        };
        let middle = hide(inner(&l0, &r1) + inner(&cover_left, &r0), middle_blinding);
        let last = hide(inner(&cover_left, &r1), last_blinding);
        let x = transcript.challenge(&[&middle, &last]);

        let l: Vec<Scalar> = (0..BITS).map(|i| l0[i] + cover_left[i] * x).collect();
        let r: Vec<Scalar> = (0..BITS).map(|i| r0[i] + r1[i] * x).collect();
        let product = inner(&l, &r).to_bytes();
        let product_blinding =
            (z * z * blinding.0 + x * middle_blinding + x * x * last_blinding).to_bytes();
        let lists_blinding = (bits_blinding + x * blinds_blinding).to_bytes();
        let w = transcript.challenge(&[&product, &product_blinding, &lists_blinding]);
        let (folds, left, right) = fold(l, r, &y, &w, &mut transcript);
        RangeProof {
            bits,
            blinds,
            middle,
            last,
            product,
            product_blinding,
            lists_blinding,
            left,
            right,
            folds,
        }
    }

    /// Check that the amount hidden in `commitment` is in range.
    pub fn verify(&self, commitment: &Commitment) -> bool {
        self.sum(commitment).map_or(false, |sum| sum.is_zero())
    }

    /// Would `verify` be true for every one of these? This is much quicker than asking each.
    pub fn verify_all(proofs: &[(&RangeProof, &Commitment)]) -> bool {
        let sums: Option<Vec<Sum>> =
            proofs.iter().map(|(proof, commitment)| proof.sum(commitment)).collect();
        sums.map_or(false, |sums| Sum::combine(sums).is_zero())
    }

    /// None if some part is missing, or isn't a valid point or number.
    fn sum(&self, whole: &Commitment) -> Option<Sum> {
        if self.folds.len() != FOLDS {
            return None;
        }
        let mut transcript = Transcript::new(whole);
        let y = transcript.challenge(&[&self.bits, &self.blinds]);
        let z = transcript.challenge(&[]);
        let x = transcript.challenge(&[&self.middle, &self.last]);
        let parts = [&self.product, &self.product_blinding, &self.lists_blinding];
        let w = transcript.challenge(&parts);
        let us: Vec<Scalar> =
            self.folds.iter().map(|fold| transcript.challenge(&[&fold.0, &fold.1])).collect();
        // Two equations have to hold. Multiply one with a number that depends on the whole
        // proof, and check the sum. Mistakes in both can't cancel out except by luck. It is a
        // hash and not a random number, so that every machine gets the same answer.
        let c = transcript.challenge(&[&self.left, &self.right]);

        let (product, product_blinding) = (scalar(self.product)?, scalar(self.product_blinding)?);
        let (a, b) = (scalar(self.left)?, scalar(self.right)?);
        let (powers, twos) = (powers(y), powers(Scalar::from(2u64)));
        let inverse_powers = self::powers(y.invert());
        let inverses: Vec<Scalar> = us.iter().map(Scalar::invert).collect();
        let sum = |numbers: &[Scalar]| numbers.iter().sum::<Scalar>();
        let known = (z - z * z) * sum(&powers) - z * z * z * sum(&twos);

        // How often each base is left over after all the folds. The first fold splits on the
        // highest bit of the index. Upside down, these are the ones for the right side.
        let shares: Vec<Scalar> = (0..BITS)
            .map(|i| {
                let is_upper = |fold: usize| i >> (FOLDS - 1 - fold) & 1 == 1;
                (0..FOLDS).map(|f| if is_upper(f) { us[f] } else { inverses[f] }).product()
            })
            .collect();

        // Everything goes on one side, and then it has to add up to nothing.
        let for_both = [
            w * (product - a * b) + c * (product - known),
            c * product_blinding - scalar(self.lists_blinding)?,
        ];
        let mut numbers = vec![
            Scalar::ONE,
            x,
            -c * z * z,
            -c * x,
            -c * x * x,
        ];
        let mut points = vec![
            RISTRETTO_BASEPOINT_POINT,
            blinding_base(),
            point(&self.bits)?,
            point(&self.blinds)?,
            point(&whole.0)?,
            point(&self.middle)?,
            point(&self.last)?,
        ];
        for (fold, (u, inverse)) in self.folds.iter().zip(us.iter().zip(&inverses)) {
            numbers.extend(&[u * u, inverse * inverse]);
            points.extend(&[point(&fold.0)?, point(&fold.1)?]);
        }
        let for_left = (0..BITS).map(|i| -z - a * shares[i]);
        let for_right = (0..BITS)
            .map(|i| z + inverse_powers[i] * (z * z * twos[i] - b * shares[BITS - 1 - i]));
        let for_bases: Vec<Scalar> = for_left.chain(for_right).collect();
        let total = bases().table.vartime_mixed_multiscalar_mul(&for_bases, &numbers, &points);
        Some(total == RistrettoPoint::identity())
    }
}

/// Fold two lists until one number of each is left, and return the points that let someone
/// follow along. Nothing here has to stay secret, because the lists are blinded already.
fn fold(
    mut l: Vec<Scalar>,
    mut r: Vec<Scalar>,
    y: &Scalar,
    w: &Scalar,
    transcript: &mut Transcript,
) -> (Vec<(Part, Part)>, Part, Part) {
    // The bases are folded too. Adding up points is slow, so only keep track of how much of
    // each one there is. After a fold, the bases at i and at i + half are in the same place.
    let mut left_shares = vec![Scalar::ONE; BITS];
    let mut right_shares = powers(y.invert());
    let mut folds = vec![];
    while l.len() > 1 {
        let (size, half) = (l.len(), l.len() / 2);
        // The lower half of one list goes with the upper half of the other.
        let cross = |lower_left: bool| {
            // One for each base, first left and then right. Half of them aren't needed.
            let mut numbers = vec![Scalar::ZERO; 2 * BITS];
            for i in 0..BITS {
                let (place, is_lower) = (i % half, i % size < half);
                if is_lower == lower_left {
                    let number = if lower_left { r[place + half] } else { r[place] };
                    // The base on the right is in the lower half when r is in the upper one.
                    numbers[BITS + i] = number * right_shares[i];
                } else {
                    let number = if lower_left { l[place] } else { l[place + half] };
                    numbers[i] = number * left_shares[i];
                }
            }
            let product = if lower_left {
                inner(&l[..half], &r[half..])
            } else {
                inner(&l[half..], &r[..half])
            };
            let table = &bases().table;
            let (number, point) = ([product * w], [RISTRETTO_BASEPOINT_POINT]);
            encode(table.vartime_mixed_multiscalar_mul(&numbers, &number, &point))
        };
        let parts = (cross(true), cross(false));
        let u = transcript.challenge(&[&parts.0, &parts.1]);
        let inverse = u.invert();
        folds.push(parts);

        for i in 0..BITS {
            let is_lower = i % size < half;
            left_shares[i] *= if is_lower { inverse } else { u };
            right_shares[i] *= if is_lower { u } else { inverse };
        }
        l = (0..half).map(|i| l[i] * u + l[i + half] * inverse).collect();
        r = (0..half).map(|i| r[i] * inverse + r[i + half] * u).collect();
    }
    (folds, l[0].to_bytes(), r[0].to_bytes())
}

/// Hide two lists in one point. This takes the same time whatever is in them.
fn hide_lists(
    base: &RistrettoPoint,
    blinding: &Scalar,
    left: &[Scalar],
    right: &[Scalar],
) -> Part {
    let numbers = once(blinding).chain(left).chain(right);
    let points = once(base).chain(&bases().left).chain(&bases().right);
    encode(RistrettoPoint::multiscalar_mul(numbers, points))
}

/// 1, x, x^2 and so on, one for each bit.
fn powers(x: Scalar) -> Vec<Scalar> {
    let mut power = Scalar::ONE;
    let mut next = || {
        let this = power;
        power *= x;
        this
    };
    (0..BITS).map(|_| next()).collect()
}

fn inner(a: &[Scalar], b: &[Scalar]) -> Scalar {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn random() -> Scalar {
    Blinding::random().0
}

fn encode(point: RistrettoPoint) -> Part {
    point.compress().to_bytes()
}

fn scalar(bytes: Part) -> Option<Scalar> {
    Scalar::from_canonical_bytes(bytes).into()
}
