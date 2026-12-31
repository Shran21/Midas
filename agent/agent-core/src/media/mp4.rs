//! A small writer of fragmented MP4 with one H.264 track, which every browser plays. A file cut
//! off after any fragment is still a whole film.

pub const TIMESCALE: u32 = 90_000;

/// The NAL units of an Annex B stream, without their start codes.
pub fn units(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at + 3 <= stream.len() {
        if stream[at..at + 3] == [0, 0, 1] {
            starts.push(at);
            at += 3;
        } else {
            at += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(index, start)| {
            let end = starts.get(index + 1).copied().unwrap_or(stream.len());
            let unit = &stream[start + 3..end];
            // Zeros before the next start code belong to that code.
            let length = unit
                .iter()
                .rposition(|byte| *byte != 0)
                .map_or(0, |at| at + 1);
            &unit[..length]
        })
        .filter(|unit| !unit.is_empty())
        .collect()
}

const fn kind(unit: &[u8]) -> u8 {
    unit[0] & 0x1f
}

/// What a decoder has to know before the first picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub width: u16,
    pub height: u16,
    sps: Vec<u8>,
    pps: Vec<u8>,
}

impl Track {
    /// From a picture that stands by itself; `None` when it lacks what a decoder needs.
    pub fn of(picture: &[u8], width: u16, height: u16) -> Option<Self> {
        let units = units(picture);
        let find = |wanted| units.iter().find(|unit| kind(unit) == wanted);
        let (sps, pps) = (find(7)?, find(8)?);
        find(5)?;
        (sps.len() >= 4 && sps.len() <= 1024 && pps.len() <= 1024).then(|| Self {
            width,
            height,
            sps: sps.to_vec(),
            pps: pps.to_vec(),
        })
    }
}

/// One picture as the file holds it.
#[derive(Clone, Debug)]
pub struct Sample {
    data: Vec<u8>,
    key: bool,
    /// How long it stays, in units of `TIMESCALE`.
    pub duration: u32,
}

impl Sample {
    pub fn new(picture: &[u8], duration: u32) -> Option<Self> {
        let mut data = Vec::with_capacity(picture.len() + 16);
        let mut key = false;
        for unit in units(picture) {
            // Parameter sets are in the header, and delimiters mean nothing in a file.
            if matches!(kind(unit), 7..=9) {
                continue;
            }
            key |= kind(unit) == 5;
            data.extend_from_slice(&(unit.len() as u32).to_be_bytes());
            data.extend_from_slice(unit);
        }
        (!data.is_empty()).then_some(Self {
            data,
            key,
            duration,
        })
    }

    pub fn size(&self) -> usize {
        self.data.len()
    }
}

fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let length = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut bytes = Vec::with_capacity(length);
    bytes.extend_from_slice(&(length as u32).to_be_bytes());
    bytes.extend_from_slice(name);
    for part in parts {
        bytes.extend_from_slice(part);
    }
    bytes
}

fn full(name: &[u8; 4], version: u8, flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    let head = (u32::from(version) << 24 | flags).to_be_bytes();
    let mut all: Vec<&[u8]> = vec![&head];
    all.extend_from_slice(parts);
    atom(name, &all)
}

fn numbers(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// The start of a file: what it is and how to decode it.
pub fn header(track: &Track) -> Vec<u8> {
    let (width, height) = (track.width.to_be_bytes(), track.height.to_be_bytes());
    let config = atom(
        b"avcC",
        &[
            &[1, track.sps[1], track.sps[2], track.sps[3], 0xff, 0xe1],
            &(track.sps.len() as u16).to_be_bytes(),
            &track.sps,
            &[1],
            &(track.pps.len() as u16).to_be_bytes(),
            &track.pps,
        ],
    );
    let entry = atom(
        b"avc1",
        &[
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0; 16],
            &width,
            &height,
            &numbers(&[0x48_0000, 0x48_0000, 0]),
            &[0, 1],
            &[0; 32],
            &[0, 0x18, 0xff, 0xff],
            &config,
        ],
    );
    let table = atom(
        b"stbl",
        &[
            &full(b"stsd", 0, 0, &[&numbers(&[1]), &entry]),
            &full(b"stts", 0, 0, &[&numbers(&[0])]),
            &full(b"stsc", 0, 0, &[&numbers(&[0])]),
            &full(b"stsz", 0, 0, &[&numbers(&[0, 0])]),
            &full(b"stco", 0, 0, &[&numbers(&[0])]),
        ],
    );
    let place = full(b"dref", 0, 0, &[&numbers(&[1]), &full(b"url ", 0, 1, &[])]);
    let media = atom(
        b"mdia",
        &[
            &full(
                b"mdhd",
                0,
                0,
                &[&numbers(&[0, 0, TIMESCALE, 0]), &[0x55, 0xc4, 0, 0]],
            ),
            &full(b"hdlr", 0, 0, &[&[0; 4], b"vide", &[0; 12], b"MIDAS\0"]),
            &atom(
                b"minf",
                &[
                    &full(b"vmhd", 0, 1, &[&[0; 8]]),
                    &atom(b"dinf", &[&place]),
                    &table,
                ],
            ),
        ],
    );
    let shown = full(
        b"tkhd",
        0,
        3,
        &[
            &numbers(&[0, 0, 1, 0, 0, 0, 0]),
            &[0; 8],
            &numbers(&MATRIX),
            &numbers(&[u32::from(track.width) << 16, u32::from(track.height) << 16]),
        ],
    );
    let movie = full(
        b"mvhd",
        0,
        0,
        &[
            &numbers(&[0, 0, TIMESCALE, 0, 0x1_0000]),
            &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &numbers(&MATRIX),
            &[0; 24],
            &numbers(&[2]),
        ],
    );
    // The volume and reserved fields above are 2 + 2 + 8 bytes.
    let extends = atom(
        b"mvex",
        &[&full(b"trex", 0, 0, &[&numbers(&[1, 1, 0, 0, 0])])],
    );
    [
        atom(b"ftyp", &[b"isom", &numbers(&[0x200]), b"isomiso6avc1mp41"]),
        atom(
            b"moov",
            &[&movie, &atom(b"trak", &[&shown, &media]), &extends],
        ),
    ]
    .concat()
}

/// Pictures that follow each other; `time` is when the first one shows.
pub fn fragment(sequence: u32, time: u64, samples: &[Sample]) -> Vec<u8> {
    const KEY: u32 = 0x0200_0000;
    const DEPENDS: u32 = 0x0101_0000;
    let build = |offset: u32| {
        let mut run = numbers(&[samples.len() as u32, offset]);
        for sample in samples {
            let flags = if sample.key { KEY } else { DEPENDS };
            run.extend(numbers(&[sample.duration, sample.data.len() as u32, flags]));
        }
        atom(
            b"moof",
            &[
                &full(b"mfhd", 0, 0, &[&numbers(&[sequence])]),
                &atom(
                    b"traf",
                    &[
                        &full(b"tfhd", 0, 0x2_0000, &[&numbers(&[1])]),
                        &full(b"tfdt", 1, 0, &[&time.to_be_bytes()]),
                        &full(b"trun", 0, 0x701, &[&run]),
                    ],
                ),
            ],
        )
    };
    // The run names where its data starts, which depends on the length of what comes before.
    let mut bytes = build(build(0).len() as u32 + 8);
    let data: Vec<&[u8]> = samples
        .iter()
        .map(|sample| sample.data.as_slice())
        .collect();
    bytes.extend(atom(b"mdat", &data));
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names and contents of the boxes at the top level of `bytes`.
    fn boxes(mut bytes: &[u8]) -> Vec<(String, &[u8])> {
        let mut found = Vec::new();
        while !bytes.is_empty() {
            let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            assert!(
                length >= 8 && length <= bytes.len(),
                "a box of {length} bytes"
            );
            found.push((
                String::from_utf8(bytes[4..8].to_vec()).unwrap(),
                &bytes[8..length],
            ));
            bytes = &bytes[length..];
        }
        found
    }

    #[test]
    fn units_are_split_and_parameter_sets_leave_the_samples() {
        let stream = [
            &[0, 0, 0, 1, 0x67, 66, 0xc0, 31, 5][..],
            &[0, 0, 0, 1, 0x68, 2],
            &[0, 0, 1, 0x65, 9, 8, 7],
        ]
        .concat();
        let found = units(&stream);
        assert_eq!(
            found,
            [&[0x67, 66, 0xc0, 31, 5][..], &[0x68, 2], &[0x65, 9, 8, 7]]
        );
        let sample = Sample::new(&stream, 3000).unwrap();
        assert!(sample.key);
        assert_eq!(sample.data, [0, 0, 0, 4, 0x65, 9, 8, 7]);
        assert!(Track::of(&stream, 640, 360).is_some());
        assert!(Track::of(&[0, 0, 1, 0x41, 1], 640, 360).is_none());
        assert!(Sample::new(&[0, 0, 1, 0x67, 1], 1).is_none());
    }

    #[test]
    fn boxes_are_closed_and_the_data_is_where_the_run_says() {
        let picture = [
            0, 0, 1, 0x67, 66, 0xc0, 31, 0, 0, 1, 0x68, 2, 0, 0, 1, 0x65, 9,
        ];
        let track = Track::of(&picture, 640, 360).unwrap();
        let head = header(&track);
        let top = boxes(&head);
        assert_eq!(top[0].0, "ftyp");
        assert_eq!(top[1].0, "moov");
        let names: Vec<_> = boxes(top[1].1).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["mvhd", "trak", "mvex"]);
        // The fixed sizes of the standard.
        assert_eq!(boxes(top[1].1)[0].1.len(), 100);
        assert_eq!(boxes(boxes(top[1].1)[1].1)[0].1.len(), 84);

        let samples = [
            Sample::new(&picture, 3000).unwrap(),
            Sample::new(&[0, 0, 1, 0x41, 7, 7], 3000).unwrap(),
        ];
        let bytes = fragment(1, 90_000, &samples);
        let top = boxes(&bytes);
        assert_eq!((top[0].0.as_str(), top[1].0.as_str()), ("moof", "mdat"));
        let run = boxes(boxes(top[0].1)[1].1)[2].1;
        let offset = u32::from_be_bytes(run[8..12].try_into().unwrap()) as usize;
        assert_eq!(&bytes[offset..offset + 5], [0, 0, 0, 2, 0x65]);
    }
}
