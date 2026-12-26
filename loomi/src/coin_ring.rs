//! The `coin_ring` crate shows that somebody owns one of several hidden coins and knows how much
//! is in it, without showing which coin it is or how much that is.
//!
//! The owner makes a stand-in: a new hidden amount with the same number in it. For each coin C in
//! the ring, C minus the stand-in is one more point. If the amounts are the same, no G is left in
//! it, only something times H, and the owner knows that something. For the other coins nobody
//! does. So the owner proves two things about the same coin, going around the ring as in
//! `ring_signature`: they know the key for its address, and the stand-in is worth the same.
//!
//!   L = s * G + c * P,  R = s * Hp(P) + c * I,  D = t * H + c * (C - stand-in)
//!
//! This is the ring signature that RingCT uses (Shen Noether, 2015), and Monero took hidden
//! amounts into use with it. Later ones are shorter. This is my own version of it, and nobody
//! who knows this field has checked it.

use commitment::{blinding_base, Blinding, Commitment};
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::{Identity, VartimeMultiscalarMul};
use hidden_payment::Coin;
use one_time_address::{point, OneTimeAddress};
use ring_signature::{finish, hash_to_point, number, KeyImage};
use sha2::{Digest, Sha512};

/// A coin in the ring: the address that owns it, and its hidden amount.
pub type Member = (OneTimeAddress, Commitment);

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct CoinRing {
    /// The mark that this coin always leaves. See `KeyImage`.
    pub image: KeyImage,
    /// The challenge for the first coin. The others follow from it.
    challenge: [u8; 32],
    /// Two for each coin: one for its key, and one for its amount.
    responses: Vec<[[u8; 32]; 2]>,
}

/// What stays the same all the way around.
struct Circle {
    transcript: Sha512,
    /// For each coin its key, the point for its image, and what is left without the stand-in.
    points: Vec<[RistrettoPoint; 3]>,
    image: RistrettoPoint,
    blinding_base: RistrettoPoint,
}

impl CoinRing {
    /// Show that `coin` is in the ring and worth as much as `stand_in`. None if either isn't
    /// true, or if this isn't the owner's copy of the coin.
    pub fn new(coin: &Coin, ring: &[Member], stand_in: &Coin, message: &[u8]) -> Option<Self> {
        let key = coin.key.as_ref()?;
        let amount = coin.commitment();
        let signer = ring.iter().position(|(to, other)| key.opens(to) && *other == amount)?;
        if coin.tokens != stand_in.tokens {
            return None;
        }
        let image = KeyImage::new(key);
        let circle = Circle::new(ring, &stand_in.commitment(), &image, message)?;

        // Start at the signer with two nonces. One used twice would give the secrets away.
        let nonces = [Blinding::random().0, Blinding::random().0];
        let mut responses: Vec<[Scalar; 2]> =
            ring.iter().map(|_| [Blinding::random().0, Blinding::random().0]).collect();
        let mut challenge = circle.next(&[
            RISTRETTO_BASEPOINT_POINT * nonces[0],
            circle.points[signer][1] * nonces[0],
            circle.blinding_base * nonces[1],
        ]);
        let mut first = challenge;
        for step in 1..ring.len() {
            let i = (signer + step) % ring.len();
            if i == 0 {
                first = challenge;
            }
            challenge = circle.follow(i, &responses[i], &challenge);
        }
        if signer == 0 {
            first = challenge;
        }

        // Back at the signer, the secrets give the responses that fit the nonces.
        let difference = coin.blinding.minus(&stand_in.blinding).0;
        responses[signer] = [nonces[0] - challenge * key.0, nonces[1] - challenge * difference];
        Some(CoinRing {
            image,
            challenge: first.to_bytes(),
            responses: responses.iter().map(|two| [two[0].to_bytes(), two[1].to_bytes()]).collect(),
        })
    }

    /// Check that the owner of one coin in the ring signed `message`, and that this coin is worth
    /// as much as `stand_in`. Whether the image was seen before is for the caller to check.
    pub fn verify(&self, ring: &[Member], stand_in: &Commitment, message: &[u8]) -> bool {
        self.closes(ring, stand_in, message).unwrap_or(false)
    }

    /// None if some part isn't a valid point or number.
    fn closes(&self, ring: &[Member], stand_in: &Commitment, message: &[u8]) -> Option<bool> {
        // An empty ring would lead back to its start without anyone signing.
        if ring.is_empty() || ring.len() != self.responses.len() {
            return Some(false);
        }
        let circle = Circle::new(ring, stand_in, &self.image, message)?;
        // An image of zero belongs to no real key.
        if circle.image == RistrettoPoint::identity() {
            return Some(false);
        }
        let first = number(&self.challenge)?;
        let mut challenge = first;
        for (i, two) in self.responses.iter().enumerate() {
            challenge = circle.follow(i, &[number(&two[0])?, number(&two[1])?], &challenge);
        }
        Some(challenge == first)
    }
}

impl Circle {
    /// The hash has everything in it that the proof is about. The number of coins goes in first,
    /// so that part of the message can't be read as one more coin.
    fn new(
        ring: &[Member],
        stand_in: &Commitment,
        image: &KeyImage,
        message: &[u8],
    ) -> Option<Self> {
        let mut transcript = Sha512::default();
        transcript.input(b"loomi coin ring");
        transcript.input(&(ring.len() as u64).to_le_bytes());
        for (to, amount) in ring {
            transcript.input(&to.key);
            transcript.input(&amount.0);
        }
        transcript.input(&stand_in.0);
        transcript.input(&image.0);
        transcript.input(message);

        let taken = stand_in.point()?;
        let points = ring.iter()
            .map(|(to, amount)| {
                Some([point(&to.key)?, hash_to_point(&to.key), amount.point()? - taken])
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Circle {
            transcript,
            points,
            image: point(&image.0)?,
            blinding_base: blinding_base(),
        })
    }

    /// Go from the challenge for one coin to the challenge for the next.
    fn follow(&self, i: usize, responses: &[Scalar; 2], challenge: &Scalar) -> Scalar {
        let [key, image_base, difference] = self.points[i];
        let add = |response, base, other| {
            RistrettoPoint::vartime_multiscalar_mul(&[response, *challenge], &[base, other])
        };
        self.next(&[
            add(responses[0], RISTRETTO_BASEPOINT_POINT, key),
            add(responses[0], image_base, self.image),
            add(responses[1], self.blinding_base, difference),
        ])
    }

    fn next(&self, points: &[RistrettoPoint; 3]) -> Scalar {
        let mut hasher = self.transcript.clone();
        for point in points {
            hasher.input(point.compress().as_bytes());
        }
        Scalar::from_bytes_mod_order_wide(&finish(hasher))
    }
}
