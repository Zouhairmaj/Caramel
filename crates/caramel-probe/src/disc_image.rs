//! The film of a Blu-ray disc image (`Film (2021).iso`, `CAR-106`), read without mounting it.
//!
//! The image's own files are found by `udf.rs`, the film by the same rules as in a
//! `BDMV` folder ([`crate::bluray`]), and [`DiscReader`] reads it as one `.m2ts` file whose
//! clips are parts of the image. The path of the film in the library is the image's.
//!
//! Nothing is decrypted: a disc still protected (AACS) is told by its stream, not by the files
//! the protection leaves on the disc, which the programs that remove it may keep. DVD images
//! are recognised, not read.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use crate::bluray::{self, Disc, FilmFiles, NoTitle};
use crate::disc_film::{DiscFilm, DiscReader};
use crate::udf::{Extent, Place, Udf, Volumes};

/// Why an image gives no film.
#[derive(Debug, Clone, PartialEq)]
pub enum NoFilm {
    /// Neither a Blu-ray nor a DVD: an installer, a backup.
    NotADisc,
    /// A DVD-Video disc, which Caramel does not read.
    Dvd,
    /// A Blu-ray whose streams are still encrypted.
    Protected,
    /// A Blu-ray without a film that can be played.
    NoTitle(NoTitle),
    /// The image, or the file system in it, cannot be read.
    Unreadable { kind: io::ErrorKind, why: String },
}

impl std::fmt::Display for NoFilm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotADisc => f.write_str("it is not a film disc"),
            Self::Dvd => f.write_str("it is a DVD, which Caramel does not play yet"),
            Self::Protected => f.write_str(
                "the disc is copy-protected (its streams are encrypted), which Caramel does not \
                 remove",
            ),
            Self::NoTitle(why) => why.fmt(f),
            Self::Unreadable { why, .. } => write!(f, "the disc image cannot be read: {why}"),
        }
    }
}

impl std::error::Error for NoFilm {}

impl From<io::Error> for NoFilm {
    fn from(error: io::Error) -> Self {
        Self::Unreadable {
            kind: error.kind(),
            why: error.to_string(),
        }
    }
}

impl From<NoFilm> for io::Error {
    fn from(why: NoFilm) -> Self {
        let kind = match &why {
            NoFilm::Unreadable { kind, .. } => *kind,
            NoFilm::NoTitle(_) => io::ErrorKind::NotFound,
            _ => io::ErrorKind::InvalidData,
        };
        Self::new(kind, why)
    }
}

/// Whether `path` is named as a disc image (`.iso`).
#[must_use]
pub fn is_disc_image(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("iso"))
}

/// What is known of an image, as long as its size and date stay the same.
struct Known {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    film: Result<Arc<DiscFilm>, NoFilm>,
}

/// Most images remembered: every byte range and every HLS piece opens the film again, and a
/// scan looks at every image. An entry takes one or two kilobytes.
const MAX_KNOWN: usize = 256;
/// Most extents remembered in all (24 bytes each).
const MAX_KNOWN_EXTENTS: usize = 100_000;

static KNOWN: Mutex<VecDeque<Known>> = Mutex::new(VecDeque::new());

/// The film of the image at `path`.
///
/// # Errors
/// [`NoFilm`] says why there is none.
pub fn film_of_image(path: &Path) -> Result<Arc<DiscFilm>, NoFilm> {
    let meta = fs::metadata(path)?;
    let modified = meta.modified().ok();
    {
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = known.iter().position(|k| k.path == path)
            && let Some(entry) = known.remove(at)
            && (entry.size, entry.modified) == (meta.len(), modified)
        {
            let film = entry.film.clone();
            known.push_back(entry);
            return film;
        }
    }
    let film = find_film(path, meta.len(), modified).map(Arc::new);
    // An error may come from the disk, or from a copy that is going on: look again next time.
    let lasting = match &film {
        Ok(_) => modified.is_some(),
        Err(why) => matches!(why, NoFilm::NotADisc | NoFilm::Dvd | NoFilm::Protected),
    };
    if lasting {
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|k| k.path != path);
        known.push_back(Known {
            path: path.to_path_buf(),
            size: meta.len(),
            modified,
            film: film.clone(),
        });
        let weight = |k: &Known| k.film.as_ref().map_or(0, |f| f.extent_count());
        let mut extents: usize = known.iter().map(weight).sum();
        while known.len() > MAX_KNOWN || extents > MAX_KNOWN_EXTENTS {
            let Some(oldest) = known.pop_front() else {
                break;
            };
            extents -= weight(&oldest);
        }
    }
    film
}

fn find_film(path: &Path, size: u64, modified: Option<SystemTime>) -> Result<DiscFilm, NoFilm> {
    let mut volumes = Volumes::of(File::open(path)?, size)?;
    let names = volumes.iso_names()?;
    let holds = |folder: &str| names.iter().any(|n| n.eq_ignore_ascii_case(folder));
    let (udf, iso9660) = (volumes.udf, volumes.iso9660());
    if udf {
        let opened = Udf::open(volumes).and_then(|mut udf| {
            let root = udf.list(udf.root())?;
            Ok((udf, root))
        });
        match opened {
            Ok((udf, root)) => {
                let folder = |name: &str| {
                    let mut folders = root.iter().filter(|e| e.folder);
                    folders.find(|e| e.name.eq_ignore_ascii_case(name))
                };
                if let Some(bdmv) = folder("BDMV") {
                    let image = Image {
                        udf,
                        bdmv: bdmv.entry,
                        path,
                        modified,
                    };
                    return film_of_blu_ray(image);
                }
                if folder("VIDEO_TS").is_some() {
                    return Err(NoFilm::Dvd);
                }
            }
            // An installer with a file system Caramel does not read is nobody's film. A failing
            // disk says nothing of the image.
            Err(error)
                if error.kind() == io::ErrorKind::InvalidData && iso9660 && !holds("BDMV") => {}
            Err(error) => return Err(error.into()),
        }
    } else if holds("BDMV") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "it is a Blu-ray copy without the UDF file system of the disc",
        )
        .into());
    }
    if holds("VIDEO_TS") {
        return Err(NoFilm::Dvd);
    }
    Err(NoFilm::NotADisc)
}

/// The `BDMV` folder of an open image.
pub(crate) struct Image<'a> {
    udf: Udf,
    bdmv: Place,
    path: &'a Path,
    modified: Option<SystemTime>,
}

impl Image<'_> {
    /// The files of the folder `name` of the disc.
    pub fn files(&mut self, name: &str) -> Option<Vec<(String, Place)>> {
        let folders = self.udf.list(self.bdmv).ok()?;
        let folder = folders
            .iter()
            .find(|e| e.folder && e.name.eq_ignore_ascii_case(name))?;
        let files = self.udf.list(folder.entry).ok()?;
        let files = files.into_iter().filter(|e| !e.folder);
        Some(files.map(|e| (e.name, e.entry)).collect())
    }

    pub fn read(&mut self, file: Place, limit: u64) -> Option<Vec<u8>> {
        self.udf.read(file, limit).ok()
    }

    pub fn extents(&mut self, file: Place) -> Option<Vec<Extent>> {
        self.udf.extents(file).ok()
    }

    pub const fn path(&self) -> &Path {
        self.path
    }

    pub const fn modified(&self) -> Option<SystemTime> {
        self.modified
    }
}

fn film_of_blu_ray(image: Image<'_>) -> Result<DiscFilm, NoFilm> {
    let size = image.udf.image_size();
    let mut disc = Disc::Image(image);
    let found = bluray::film_files(&mut disc);
    let Disc::Image(mut image) = disc else {
        return Err(NoFilm::NoTitle(NoTitle::Unreadable));
    };
    // A playlist that could not be read may be the film's.
    if let Some(error) = image.udf.failure() {
        return Err(error.into());
    }
    let film = match found.map_err(NoFilm::NoTitle)? {
        FilmFiles {
            joined: Some(film), ..
        } => film,
        FilmFiles {
            clip,
            languages,
            incomplete,
            ..
        } => DiscFilm::alone(clip, languages, incomplete),
    };
    // A playlist plays a clip twice at most, and clips share nothing on a real disc.
    if film.size() > size.saturating_mul(2) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "its files overlap").into());
    }
    let film = Arc::new(film);
    if is_encrypted(&film)? {
        return Err(NoFilm::Protected);
    }
    Ok(Arc::unwrap_or_clone(film))
}

/// AACS encrypts streams by units of 32 packets of 192 bytes, all but the first 16 bytes.
const UNIT: usize = 32 * 192;
/// Places of the film looked at.
const SAMPLES: u64 = 8;

/// Whether the stream of `film` is encrypted: in half or more of the units looked at, the
/// first packet can be recognised but most of the others cannot.
fn is_encrypted(film: &Arc<DiscFilm>) -> io::Result<bool> {
    let mut reader = DiscReader::new(Arc::clone(film));
    let (mut seen, mut encrypted) = (0, 0);
    for n in 0..SAMPLES {
        let at = film.unit_start(film.size() / SAMPLES * n, UNIT as u64);
        let mut unit = vec![0; UNIT];
        reader.seek(SeekFrom::Start(at))?;
        match reader.read_exact(&mut unit) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => continue,
            read => read?,
        }
        let mut synced = unit
            .as_chunks::<192>()
            .0
            .iter()
            .map(|packet| packet[4] == 0x47);
        if synced.next() == Some(true) {
            seen += 1;
            // Chance alone gives one byte in 256.
            encrypted += usize::from(synced.filter(|s| *s).count() < 16);
        }
    }
    Ok(encrypted * 2 >= seen.max(1))
}
