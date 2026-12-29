//! The `coin_look` crate is what the maker of a coin says about it, and a picture. Both are signed together with the
//! coin and never change, so nobody can sell a boat today and call it something else tomorrow. Nobody checks whether
//! any of it is true.
//!
//! Other chains, as far as I know, mostly write down only an address where the picture is. Then whoever looks at a coin
//! asks a stranger's computer for it, and that one learns who looked and when. It can also show another picture later, or
//! none. Here the picture itself is in the ledger, next to the coin, and looking at it asks nobody.
//!
//! So it has to be small: 32 by 32 dots, in 16 colors that are the same for everyone. It takes 512 bytes, and it
//! always has that size, so there is nothing in it that a program could trip over. A ledger keeps everything for ever,
//! and nobody can put a photo of somebody in there.
//!
//! The text has plain letters, numbers and a few signs. There is no slash and no at sign, so it can't be a link that
//! people click on. The cost is the same as in `coin_name`: most languages can't be written properly.

use std::result::Result;

/// How many dots a picture has in each direction.
pub const DOTS: usize = 32;

/// How long the text may be.
pub const TEXT_LETTERS: usize = 200;

/// The signs that a text may have besides letters, numbers and single spaces.
const SIGNS: &str = ".,:;!?'()-+%";

/// Red, green and blue for each color. In a picture that somebody types, the first is 0 and the last is f.
pub const COLORS: [[u8; 3]; 16] = [
    [255, 255, 255], [0, 0, 0], [96, 96, 104], [176, 176, 184],
    [214, 48, 49], [240, 128, 48], [250, 208, 64], [255, 232, 176],
    [40, 140, 70], [130, 200, 80], [30, 70, 160], [70, 150, 230],
    [160, 220, 240], [110, 60, 150], [240, 150, 190], [130, 80, 45],
];

/// The rows from the top down, each from left to right. Every byte is two dots.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Picture(Vec<u8>);

impl Picture {
    /// Read a picture that somebody typed: one line for each row, with a sign from 0 to f for each dot.
    pub fn read(text: &str) -> Result<Self, String> {
        let rows: Vec<&str> = text.lines().map(str::trim).filter(|row| !row.is_empty()).collect();
        if rows.len() != DOTS || rows.iter().any(|row| row.chars().count() != DOTS) {
            return Err(format!("a picture has {} rows with {} dots each", DOTS, DOTS));
        }
        let dots: Option<Vec<u8>> = rows.iter().flat_map(|row| row.chars())
            .map(|dot| dot.to_digit(16).map(|color| color as u8)).collect();
        let dots = dots.ok_or("each dot of a picture is a number from 0 to 9, or a letter from a to f")?;
        Ok(Picture(dots.chunks(2).map(|two| two[0] << 4 | two[1]).collect()))
    }

    /// The same text that `read` takes.
    pub fn write(&self) -> String {
        let rows = self.0.chunks(DOTS / 2);
        rows.map(|row| row.iter().map(|two| format!("{:02x}", two)).collect::<String>() + "\n").collect()
    }

    /// A file that browsers and other programs can show. This is the oldest kind of BMP, which writes down each dot
    /// and packs nothing. Its rows go from the bottom up.
    pub fn to_bmp(&self) -> Vec<u8> {
        let start = 14 + 40 + 16 * 4;
        let mut file = b"BM".to_vec();
        let mut put = |numbers: &[u32]| numbers.iter().for_each(|number| file.extend(&number.to_le_bytes()));
        put(&[(start + self.0.len()) as u32, 0, start as u32]);
        // One layer with four bits for each dot.
        put(&[40, DOTS as u32, DOTS as u32, 1 | 4 << 16, 0, self.0.len() as u32, 0, 0, 16, 0]);
        COLORS.iter().for_each(|color| file.extend(&[color[2], color[1], color[0], 0]));
        self.0.chunks(DOTS / 2).rev().for_each(|row| file.extend(row));
        file
    }

    /// The same file as a link that has all of it inside. A page can show the picture with this and asks nobody for it.
    pub fn to_link(&self) -> String {
        format!("data:image/bmp;base64,{}", base64(&self.to_bmp()))
    }

    /// Lines that show the picture in a terminal. Each sign is the upper half of a box, with one color for the half and
    /// another for what is behind it, so it stands for two dots.
    pub fn to_terminal(&self) -> Vec<String> {
        let color = |x: usize, y: usize| {
            let two = self.0[(y * DOTS + x) / 2];
            let dot = COLORS[usize::from(if x % 2 == 0 { two >> 4 } else { two & 15 })];
            format!("{};{};{}", dot[0], dot[1], dot[2])
        };
        (0..DOTS / 2).map(|row| {
            let signs = (0..DOTS).map(|x| format!("\u{1b}[38;2;{};48;2;{}m\u{2580}", color(x, row * 2), color(x, row * 2 + 1)));
            signs.collect::<String>() + "\u{1b}[0m"
        }).collect()
    }
}

/// The usual way to write bytes as text (RFC 4648).
pub(crate) fn base64(bytes: &[u8]) -> String {
    let signs = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes.chunks(3).map(|three| {
        let all = (0..3).fold(0u32, |all, i| all << 8 | u32::from(three.get(i).cloned().unwrap_or(0)));
        (0..4).map(|i| {
            if i <= three.len() { char::from(signs[(all >> (18 - 6 * i) & 63) as usize]) } else { '=' }
        }).collect::<String>()
    }).collect()
}

/// What a maker says and shows. Both can be missing.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Default)]
pub struct CoinLook {
    text: String,
    picture: Option<Picture>,
}

impl CoinLook {
    /// The error says in plain words what is wrong.
    pub fn new(text: &str, picture: Option<Picture>) -> Result<Self, String> {
        let look = CoinLook { text: text.to_string(), picture };
        look.check()?;
        Ok(look)
    }

    /// Read a file that somebody typed: first what they say, on one or more lines, then an empty line, and then the
    /// picture, see `Picture::read`. The picture can be left out.
    pub fn read(file: &str) -> Result<Self, String> {
        let lines: Vec<&str> = file.lines().map(str::trim).collect();
        let end = lines.iter().position(|line| line.is_empty()).unwrap_or(lines.len());
        let rest = lines[end..].join("\n");
        let picture = if rest.trim().is_empty() { None } else { Some(Picture::read(&rest)?) };
        Self::new(&lines[..end].join(" "), picture)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn picture(&self) -> Option<&Picture> {
        self.picture.as_ref()
    }

    /// Somebody else may have put this together, so every machine looks at it again.
    pub fn check(&self) -> Result<(), String> {
        if !self.text.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || SIGNS.contains(c)) {
            return Err(format!("what you say about a coin can only have the letters a to z, numbers, spaces and {} in it",
                SIGNS));
        }
        if self.text.len() > TEXT_LETTERS {
            return Err(format!("what you say about a coin can have {} letters at most", TEXT_LETTERS));
        }
        if !self.text.is_empty() && self.text.split(' ').any(|word| word.is_empty()) {
            return Err("what you say about a coin can only have single spaces, and only between words".to_string());
        }
        if self.picture.as_ref().map_or(false, |picture| picture.0.len() != DOTS * DOTS / 2) {
            return Err(format!("a picture has {} rows with {} dots each", DOTS, DOTS));
        }
        Ok(())
    }
}
