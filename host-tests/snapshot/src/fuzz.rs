//! Fuzzing, with Bolero: the record is read back from flash after System
//! OFF, where it may be anything (erased, half-written, worn, a record of
//! an older layout). The tests above try one of each; these try any
//! header and any samples, with any byte changed, read back in pieces of
//! any size, against the layout in the module's docs.
//!
//! `cargo test` runs each harness over a few hundred random inputs (and
//! any saved in a corpus), so they're regression tests too. To fuzz one
//! properly (nightly, for the sanitizer):
//!
//! ```text
//! cargo +nightly bolero test fuzz::any_change_to_a_record_is_caught --engine libfuzzer -T 10min
//! ```

use super::snapshot::*;

/// FNV-1a over `bytes`, from `hash`, as its authors define it (32-bit:
/// XOR the byte in, then multiply by the prime 16777619, modulo 2³²).
fn fnv1a(hash: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(hash, |hash, &byte| {
        ((u64::from(hash ^ u32::from(byte)) * 16_777_619) % (1 << 32)) as u32
    })
}

/// Any header fits in its 32 bytes and reads back as it was, if it holds
/// no more minutes than a record can ([`MAX_MINUTES`]); and any 32 bytes
/// read as a header are those bytes, by the table in the module's docs:
/// a fresh record's, with the magic `urH1` and the consumed word erased,
/// synced only with the synced word `sync`. A resting heart rate is the
/// exception both ways: one that no reading could be is written erased,
/// and read as none.
#[test]
fn any_header_reads_back_as_written() {
    bolero::check!()
        .with_type::<(
            (u32, u16, i32, u32, u32, bool, (u8, u8)),
            [u8; HEADER_BYTES],
        )>()
        .for_each(
            |&((first_minute, minutes, day, steps, checksum, synced, resting), bytes)| {
                let header = Header {
                    first_minute,
                    minutes,
                    day,
                    steps,
                    checksum,
                    synced,
                    resting,
                };
                let written = header.to_bytes();
                assert_eq!(&written[..4], b"urH1");
                assert_eq!(&written[24..28], &[0xFF; 4], "the consumed word, erased");
                let plausible = |bpm: u8| (RESTING_MIN..=RESTING_MAX).contains(&bpm);
                let kept = |bpm: u8| if plausible(bpm) { bpm } else { 0 };
                assert_eq!(
                    written[10..12],
                    [resting.0, resting.1].map(|bpm| if plausible(bpm) { bpm } else { 0xFF })
                );
                let expected = (usize::from(minutes) <= MAX_MINUTES).then_some(Header {
                    resting: (kept(resting.0), kept(resting.1)),
                    ..header
                });
                assert_eq!(Header::from_bytes(&written), expected);

                // Any bytes: now and then with the magic and an erased
                // consumed word, so that they're read.
                let mut bytes = bytes;
                if bytes[31] & 1 != 0 {
                    bytes[..4].copy_from_slice(b"urH1");
                    bytes[24..28].fill(0xFF);
                    bytes[9] &= 0x07;
                }
                let read = Header::from_bytes(&bytes);
                let fresh = &bytes[..4] == b"urH1" && bytes[24..28] == [0xFF; 4];
                let minutes = u16::from_le_bytes([bytes[8], bytes[9]]);
                assert_eq!(read.is_some(), fresh && usize::from(minutes) <= MAX_MINUTES);
                if let Some(read) = read {
                    assert_eq!(read.synced, &bytes[28..32] == b"sync");
                    assert_eq!(read.resting, (kept(bytes[10]), kept(bytes[11])));
                    let again = read.to_bytes();
                    assert_eq!(again[..10], bytes[..10]);
                    assert_eq!(again[12..28], bytes[12..28]);
                }
            },
        );
}

/// What `system_off::restore` does with a record: the header and the
/// samples, if they check out, the samples' checksum taken over the
/// pieces they're read back in (each `cuts` long, the rest at the end).
fn read<'a>(bytes: &'a [u8], cuts: &[u16]) -> Option<(Header, &'a [u8])> {
    let header = Header::from_bytes(bytes.get(..HEADER_BYTES)?.try_into().expect("32 bytes"))?;
    let samples = bytes
        .get(HEADER_BYTES..)?
        .get(..usize::from(header.minutes) * SAMPLE_BYTES)?;
    let mut hash = CHECKSUM_SEED;
    let mut rest = samples;
    for &cut in cuts {
        let (now, later) = rest.split_at(usize::from(cut).min(rest.len()));
        hash = checksum(hash, now);
        rest = later;
    }
    hash = checksum(hash, rest);
    (header.expected_checksum(hash) == header.checksum).then_some((header, samples))
}

/// How a build from 0.9.0 to 0.12.2-rc.2 checks a record, which a
/// downgrade to one still must pass: those builds never read bytes
/// 10..12 (reserved then, the resting heart rates now), and compare the
/// checksum with that of the header as they'd write it, those bytes
/// erased. From the bytes, not through today's `Header`.
fn an_older_build_restores(record: &[u8]) -> bool {
    let word = |i: usize| u32::from_le_bytes(record[i..i + 4].try_into().expect("4 bytes"));
    let minutes = usize::from(u16::from_le_bytes([record[8], record[9]]));
    if &record[..4] != b"urH1" || word(24) != u32::MAX || minutes > MAX_MINUTES {
        return false;
    }
    let Some(samples) = record[HEADER_BYTES..].get(..minutes * SAMPLE_BYTES) else {
        return false;
    };
    let mut rewritten = [0xFF; HEADER_BYTES];
    rewritten[4..10].copy_from_slice(&record[4..10]);
    rewritten[12..20].copy_from_slice(&record[12..20]);
    fnv1a(fnv1a(CHECKSUM_SEED, samples), &rewritten[4..20]) == word(20)
}

/// A record as `system_off::save` writes it (samples, then the header
/// sealed with their checksum) reads back, in pieces of any size, and an
/// older build restores it too, whatever resting heart rates it holds
/// (which that build ignores). With any one byte changed, it's refused,
/// by both, unless the byte is a resting heart rate's, which then reads
/// as whatever it has become, if a reading could be that, or as none; or
/// the synced word's, which then reads as not knowing (the safe way
/// round; see the module's docs). FNV-1a catches every change of a
/// single byte: XOR with a byte, and multiplying by an odd prime modulo
/// 2³², are both one-to-one.
#[test]
fn any_change_to_a_record_is_caught() {
    bolero::check!()
        .with_type::<(
            (u32, i32, u32, bool, (u8, u8)),
            Vec<u8>,
            u8,
            Option<(u16, u8)>,
            Vec<u16>,
        )>()
        .for_each(
            |&(
                (first_minute, day, steps, synced, resting),
                ref samples,
                times,
                change,
                ref cuts,
            )| {
                // Up to a day of samples: the first byte says how many times
                // over.
                let samples = samples.repeat(1 + usize::from(times) % 64);
                let minutes = (samples.len() / SAMPLE_BYTES).min(MAX_MINUTES);
                let samples = &samples[..minutes * SAMPLE_BYTES];
                let mut header = Header {
                    first_minute,
                    minutes: minutes as u16,
                    day,
                    steps,
                    checksum: 0,
                    synced,
                    // As a boot reads them back.
                    resting: (resting_from_byte(resting.0), resting_from_byte(resting.1)),
                };
                header.checksum = header.expected_checksum(fnv1a(CHECKSUM_SEED, samples));
                let mut record = header.to_bytes().to_vec();
                record.extend_from_slice(samples);

                let Some((at, bits)) = change.filter(|&(_, bits)| bits != 0) else {
                    assert_eq!(read(&record, cuts), Some((header, samples)));
                    assert!(an_older_build_restores(&record));
                    return;
                };
                let at = usize::from(at) % record.len();
                record[at] ^= bits;
                let resting_byte = (10..12).contains(&at);
                let synced_word = (28..32).contains(&at);
                let read = read(&record, cuts);
                assert_eq!(
                    read.is_some(),
                    resting_byte || synced_word,
                    "byte {at} changed"
                );
                assert_eq!(
                    an_older_build_restores(&record),
                    read.is_some(),
                    "byte {at} changed"
                );
                if synced_word {
                    assert!(read.is_some_and(|(header, _)| !header.synced));
                }
                if resting_byte {
                    let (read, _) = read.expect("checked above");
                    let mut expected = header;
                    let changed = resting_from_byte(record[at]);
                    if at == 10 {
                        expected.resting.0 = changed;
                    } else {
                        expected.resting.1 = changed;
                    }
                    assert_eq!(read, expected);
                }
            },
        );
}

/// FNV-1a, in pieces of any size, is FNV-1a: [`checksum`] continues where
/// the last piece left off.
#[test]
fn checksum_in_any_pieces_is_fnv1a() {
    bolero::check!()
        .with_type::<(u32, Vec<u8>, Vec<u16>)>()
        .for_each(|(seed, bytes, cuts)| {
            let mut hash = *seed;
            let mut rest = &bytes[..];
            for &cut in cuts {
                let (now, later) = rest.split_at(usize::from(cut).min(rest.len()));
                hash = checksum(hash, now);
                rest = later;
            }
            assert_eq!(checksum(hash, rest), fnv1a(*seed, bytes));
        });
}

/// For any newest minute and end of the log (within a few thousand
/// years of 1970, in minutes), and any room: the record starts no earlier
/// than its room allows, and no later than the minute after the newest;
/// it holds every minute after the log's end, as far as there's room;
/// and without a log (or with one past the newest minute), all there's
/// room for.
#[test]
fn the_record_starts_where_the_log_ends() {
    bolero::check!()
        .with_type::<(i32, Option<i32>, u16)>()
        .for_each(|&(newest, logged, room)| {
            let (newest, logged) = (i64::from(newest), logged.map(i64::from));
            let room = usize::from(room) % MAX_MINUTES + 1;
            let from = unlogged_from(newest, logged, room);
            let oldest = newest - room as i64 + 1;
            assert!((oldest..=newest + 1).contains(&from), "{from} for {newest}");
            match logged {
                Some(logged) if logged <= newest => assert_eq!(from, (logged + 1).max(oldest)),
                _ => assert_eq!(from, oldest),
            }
        });
}
