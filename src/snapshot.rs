//! The record that carries the newest of the activity history across
//! System OFF (see [`crate::system_off`]) and a crash: its format, which
//! minutes go in it, and which of the saved records a boot restores.
//!
//! Hardware-free, so it's tested on the host (`host-tests/snapshot`).
//!
//! The record holds the minutes that aren't in the activity log yet (see
//! [`crate::spill`], which has every minute a fetch could have sent):
//! those a fetch would hold back for now, a night under way above all
//! (see [`crate::sleep_hold`]), and the bucket under way. Their kinds are
//! still being revised, minute by minute, which is why they're rewritten
//! whole rather than appended. (Up to 0.11.3-rc.4 there was no log, and
//! the record held everything the phone hadn't fetched, up to the day
//! the history held then: 8.6 KB rewritten every two minutes by the time the
//! phone had been away for a day, and nothing older.)
//!
//! There are two kinds of record, in the same format:
//!
//! - **The planned record**, one, written right before the watch resets
//!   on purpose (an update, System OFF), in place of the last.
//! - **Checkpoints** (see below), written every
//!   [`CHECKPOINT_MINUTES`] while the clock runs, in slots taken in turn,
//!   for a reset nobody planned: a crash, or the watchdog. RAM can't carry
//!   the history across one, as the bootloader, which runs at every
//!   reset, overwrites all but the top few KB of our statics (see
//!   `memory.x`), and the history alone is 5.2 KB.
//!
//! ## Checkpoints
//!
//! A checkpoint is the planned record's save, every [`CHECKPOINT_MINUTES`],
//! into the next of [`CHECKPOINT_SLOTS`] slots. A boot restores the newest
//! usable record of them all ([`newer_checkpoint`]), or the planned record
//! if no checkpoint is newer.
//!
//! - A save cut short (by the crash itself, say) leaves its slot without a
//!   record, as the header goes last; the slot before still holds the
//!   previous checkpoint, a few minutes older.
//! - Each save erases only the sectors its record needs ([`erase_bytes`]):
//!   one, unless a fetch is holding back more than ~11 hours (a watch
//!   left lying still, taken for asleep). With 32 slots, each sector is
//!   erased at most every 64 minutes, 23 times a day: a flash rated for
//!   100,000 erases lasts 12 years. By day a record is a few dozen
//!   bytes, and the erase (~50 ms) is nearly all a save costs.
//!
//!   TODO: by day, several checkpoints would fit one sector, one after
//!   the other, for an erase every hour or so instead of every two
//!   minutes; a boot would then look for records within a slot too.
//! - What's in a checkpoint is what the history held (minus what the log
//!   has): a crash that scribbled over the history before the checkpoint
//!   puts back the same scribbles, no worse than the history the firmware
//!   was already using. Every 6-byte sample is a valid one (plain integers,
//!   and flags whose unknown values read as unknown), and the history files
//!   any minute, so nothing restored can index out of bounds; what's
//!   checked is that the record is whole (its checksum), sensibly long, and
//!   from this side of the last planned reset and within a day of the
//!   clock ([`newer_checkpoint`]: a day, though the history holds less,
//!   as what it can't hold of a record goes into the log).
//! - A checkpoint isn't retired once restored: the next one supersedes
//!   it, holding whatever it held that hasn't gone into the log since.
//!   The one kind that is retired is a checkpoint dated after a record
//!   saved later ([`from_a_clock_ahead`]), which would otherwise pass
//!   for the newest.
//!
//! The record is a 32-byte header followed by one 6-byte sample per minute
//! (the in-RAM [`crate::activity::Sample`], verbatim) from the first minute
//! after the log's last to the newest (one with none starts just after
//! the newest: see [`empty_from`]):
//!
//! | Offset | Size | Field |
//! |---:|---:|---|
//! | 0 | 4 | magic, `urH1` |
//! | 4 | 4 | first minute (UTC minutes since 1970) |
//! | 8 | 2 | minutes |
//! | 10 | 1 | resting heart rate awake (BPM, or erased: none; see below) |
//! | 11 | 1 | resting heart rate asleep (likewise) |
//! | 12 | 4 | today's local date (days since 1970, or [`UNKNOWN_DAY`]) |
//! | 16 | 4 | today's steps |
//! | 20 | 4 | checksum (FNV-1a over the samples, then bytes 4..20, with bytes 10..12 taken as erased) |
//! | 24 | 4 | consumed: erased while fresh, 0 once restored and synced |
//! | 28 | 4 | synced: `sync` if the phone's copy ends just before the first minute, else erased |
//!
//! The header is written last, so a save cut short leaves no valid record.
//! The consumed word is cleared in place (NOR flash can always clear bits),
//! so retiring a record costs no erase.
//!
//! The synced word says the watch knew where the phone's copy of the
//! history ended, from a fetch it answered (see
//! `system_off::synced_through`), so the next fetch can start at the
//! record's first minute. (Since the log, that's noted there, at each
//! fetch, and a boot goes by the later of the two: the word matters for
//! a record an older build saved before an update, and for an older
//! build restoring this one's.) Without it, the phone may already have some of
//! the record's minutes, and the next fetch starts after what the phone
//! asks for (see [`crate::gb_buckets::start`]). It came after the rest,
//! which is why it's outside the checksum: older builds restore a record
//! with it, and a record from one, which leaves it erased, reads as not
//! knowing (as it didn't: those builds sent a sample a minute, which
//! Gadgetbridge may hold). Only the exact word counts, so a stray change
//! to it only ever forgets.
//!
//! The resting heart rates are the heart schedule's estimates (see
//! `heart_schedule::Schedule::resting`), which it would otherwise learn
//! afresh after every reset, from whatever the first readings happen to
//! be. (A sealed watch's 54 was, after an update, relearnt as 74 from
//! readings half an hour after a gym session, and was still 74 hours
//! later: awake, few readings count as resting ones.) They came after
//! the rest too (0.12.2), in two bytes that were reserved until then,
//! and written erased:
//!
//! - The checksum takes the two as erased whatever they hold, though
//!   they're within its span. Every build since the first (0.9.0)
//!   checks a record against the header as it would itself have written
//!   it ([`Header::expected_checksum`]), reserved bytes erased, and none
//!   looks at the two otherwise. Were they in the checksum, those builds
//!   would turn down the whole record, and a downgrade would lose the
//!   activity with the estimates; as it is, it loses only the estimates.
//! - So nothing checks them but their range: a byte counts only from
//!   [`RESTING_MIN`] to [`RESTING_MAX`], what a reading can be, and so
//!   an estimate. Anything else is no estimate ([`resting_from_byte`]):
//!   the erased byte (0xFF) of a record from an older build, or of a
//!   schedule that hadn't learnt one yet, and a 0. A stray change that
//!   stays in range restores a wrong estimate, which the schedule then
//!   corrects as it would its own; a record half written has no usable
//!   checksum, as ever.
//! - A record without estimates is, byte for byte, what an older build
//!   would have written.

/// The header's size, before the samples.
pub const HEADER_BYTES: usize = 32;
/// One minute's sample.
pub const SAMPLE_BYTES: usize = 6;
/// The most minutes a record holds: a day, which was the whole in-RAM
/// history up to 0.11.3-rc.4, whose records hold all of it that the phone
/// hadn't fetched. A boot must still read those (after an update from
/// such a build: see `system_off::restore`, which moves what the history
/// no longer has room for into the activity log), so this stays, though
/// what's saved now is at most the history's 14½ hours
/// (`minute_ring::MINUTES`), and nearly always far less.
pub const MAX_MINUTES: usize = 24 * 60;
/// The whole record at its largest.
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_MINUTES * SAMPLE_BYTES;

const MAGIC: u32 = u32::from_le_bytes(*b"urH1");
/// Where the consumed word is, from the record's start.
pub const CONSUMED_OFFSET: u32 = 24;
/// What the consumed word becomes once the record has done its job.
pub const CONSUMED: u32 = 0;
/// Where the synced word is, from the record's start.
const SYNCED_OFFSET: usize = 28;
/// The synced word, when the phone's copy ends just before the first
/// minute.
const SYNCED: u32 = u32::from_le_bytes(*b"sync");
/// An erased word: a fresh record's consumed word.
const ERASED: u32 = u32::MAX;
/// Where the resting heart rates are, from the record's start: awake,
/// then asleep, a byte each.
const RESTING_OFFSET: usize = 10;
/// An erased byte: no resting heart rate.
const NO_RESTING: u8 = 0xFF;
/// The lowest and highest resting heart rates (BPM) a record holds: the
/// range of a reading (`ppg`'s, which `system_off` checks these against),
/// and an estimate is never outside its readings' (it starts between two
/// of them, and each step is towards one). Bytes outside it are no
/// estimate (see the module docs).
pub const RESTING_MIN: u8 = 40;
pub const RESTING_MAX: u8 = 200;

/// The resting heart rate a record's byte holds, in BPM, or 0 for none
/// (as the heart schedule has it): any byte outside
/// [`RESTING_MIN`]`..=`[`RESTING_MAX`], the erased one of an older
/// build's record among them (see the module docs).
pub fn resting_from_byte(byte: u8) -> u8 {
    if (RESTING_MIN..=RESTING_MAX).contains(&byte) {
        byte
    } else {
        0
    }
}

/// The byte a record holds for a resting heart rate (BPM; 0: none): its
/// own, or the erased byte for one a boot wouldn't restore anyway
/// ([`resting_from_byte`]), so that a record never says more than a boot
/// reads of it.
fn resting_to_byte(bpm: u8) -> u8 {
    match resting_from_byte(bpm) {
        0 => NO_RESTING,
        bpm => bpm,
    }
}

/// Today's date when the clock wasn't known (steps can still have been
/// counted then).
pub const UNKNOWN_DAY: i32 = i32::MIN;

/// FNV-1a's offset basis: where [`checksum`] starts, over the samples.
pub const CHECKSUM_SEED: u32 = 0x811C_9DC5;

/// FNV-1a, continued over `bytes`: enough to tell a record from leftover
/// or half-written flash, which is all it's for.
pub fn checksum(mut hash: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    hash
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The first sample's UTC minute since 1970 (32 bits last until the
    /// year 10136).
    pub first_minute: u32,
    pub minutes: u16,
    /// Local days since 1970, or [`UNKNOWN_DAY`].
    pub day: i32,
    pub steps: u32,
    pub checksum: u32,
    /// Whether the phone's copy of the history ends just before
    /// `first_minute`, as far as the watch knew (see the module docs).
    pub synced: bool,
    /// The resting heart rate estimates, awake and asleep, in BPM (0:
    /// none; see the module docs). Not in the checksum.
    pub resting: (u8, u8),
}

impl Header {
    /// The record's checksum, given the samples' (see [`checksum`]): that,
    /// continued over the header's own fields. (Samples first, so a writer
    /// can fill in the header after them.)
    ///
    /// The resting heart rates aren't among those fields, though their
    /// bytes are in the span: they're taken as erased, which is what
    /// builds that knew them as reserved wrote, and still take them for
    /// when they check a record (see the module docs). Changing what's
    /// hashed here makes every older build drop this one's records.
    pub fn expected_checksum(&self, samples: u32) -> u32 {
        let mut bytes = self.to_bytes();
        bytes[RESTING_OFFSET..][..2].fill(NO_RESTING);
        checksum(samples, &bytes[4..20])
    }

    pub fn to_bytes(self) -> [u8; HEADER_BYTES] {
        let mut bytes = [0xFF; HEADER_BYTES];
        bytes[0..4].copy_from_slice(&MAGIC.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.first_minute.to_le_bytes());
        bytes[8..10].copy_from_slice(&self.minutes.to_le_bytes());
        bytes[RESTING_OFFSET] = resting_to_byte(self.resting.0);
        bytes[RESTING_OFFSET + 1] = resting_to_byte(self.resting.1);
        bytes[12..16].copy_from_slice(&self.day.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.steps.to_le_bytes());
        bytes[20..24].copy_from_slice(&self.checksum.to_le_bytes());
        if self.synced {
            bytes[SYNCED_OFFSET..][..4].copy_from_slice(&SYNCED.to_le_bytes());
        }
        bytes
    }

    /// A fresh record's header, or `None` for anything else: erased flash,
    /// a consumed record, or nonsense. The samples' checksum is still the
    /// caller's to check.
    pub fn from_bytes(bytes: &[u8; HEADER_BYTES]) -> Option<Self> {
        let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("4 bytes"));
        if word(0) != MAGIC || word(CONSUMED_OFFSET as usize) != ERASED {
            return None;
        }
        let header = Self {
            first_minute: word(4),
            minutes: u16::from_le_bytes([bytes[8], bytes[9]]),
            day: word(12) as i32,
            steps: word(16),
            checksum: word(20),
            synced: word(SYNCED_OFFSET) == SYNCED,
            resting: (
                resting_from_byte(bytes[RESTING_OFFSET]),
                resting_from_byte(bytes[RESTING_OFFSET + 1]),
            ),
        };
        (usize::from(header.minutes) <= MAX_MINUTES).then_some(header)
    }
}

/// The first minute worth saving, given the newest minute in the
/// history, the last minute the activity log is complete up to (if it
/// holds any; see [`crate::spill`]), and how many minutes the record has
/// room for.
///
/// The log has every minute a fetch could have sent, so the record starts
/// after it: with what a fetch holds back, and the bucket under way. A
/// log that ends after the newest minute says nothing of the minutes the
/// history holds now, as the clock has gone back since (see
/// [`crate::minute_ring`]); nor does no log. Then all of the history
/// goes in the record, as before there was a log, as far as there's room.
pub fn unlogged_from(newest: i64, logged: Option<i64>, room: usize) -> i64 {
    let oldest = newest - room as i64 + 1;
    match logged.filter(|&logged| logged <= newest) {
        Some(logged) => (logged + 1).max(oldest),
        None => oldest,
    }
}

/// Where the activity log will end (its last minute) once it has let go
/// of the minutes from `back` on, if it's about to: it holds minutes up
/// to `logged`, if any, and reaches `back`. `None` if it has nothing to
/// let go of.
///
/// The log lets go of minutes whose samples have changed since they went
/// in, or may yet (see `system_off::keep`). From then on they're in the
/// history alone, and in the next record, which starts where the log ends
/// ([`unlogged_from`]). So a record is saved first, by where the log
/// will end, this: a reset between the two then finds them in the record
/// (and, if the log hadn't let go yet, in the log as they were). The
/// other way round, a reset in between finds them in neither, as the
/// records from before start where the log ended then: a whole night,
/// after a reset in the morning (see `system_off::serve`).
pub fn taken_back(logged: Option<i64>, back: i64) -> Option<i64> {
    logged.filter(|&logged| back <= logged).map(|_| back - 1)
}

impl Header {
    /// The minute the record was saved as of: the one after the newest
    /// minute the history had then. Every record runs to that minute (an
    /// empty one starts there; see [`empty_from`]), so this orders them by
    /// when they were saved, as far as the clock knew.
    pub fn as_of(&self) -> u32 {
        self.first_minute.saturating_add(u32::from(self.minutes))
    }
}

/// Where a record with no minutes starts, given the history's newest
/// minute: just after it, so that its [`Header::as_of`] still says when it
/// was saved, and it outranks every older record. (Before the clock was
/// ever known there's no newest minute, and it starts at 0.)
pub fn empty_from(newest: Option<i64>) -> u32 {
    newest.map_or(0, |newest| {
        (newest + 1).clamp(0, i64::from(u32::MAX)) as u32
    })
}

/// The as-of minute (see [`Header::as_of`]) of any record with the magic
/// and a sensible length, fresh or consumed: for the planned record, which
/// says, even after it's done its job, when the last planned reset was.
pub fn as_of_any(bytes: &[u8; HEADER_BYTES]) -> Option<u32> {
    let mut fresh = *bytes;
    let consumed = CONSUMED_OFFSET as usize;
    fresh[consumed..consumed + 4].copy_from_slice(&ERASED.to_le_bytes());
    Header::from_bytes(&fresh).map(|header| header.as_of())
}

// ==============================================================================
// Checkpoints (see the module docs)
// ==============================================================================

/// How often, in minutes of the clock, the activity is checkpointed (at
/// each minute that's a multiple of it). A crash loses the minutes since
/// the last one: at most this, and the reset's few seconds. Each costs an
/// erase and a write of a sector or so of the SPI flash, ~0.3 µAh: ~10 µA
/// averaged over a day, 1.5% of the watch's ~0.7 mA. The wearer would
/// rather spend the battery than lose readings.
pub const CHECKPOINT_MINUTES: i64 = 2;
/// How many slots the checkpoints take turns in (see the module docs).
pub const CHECKPOINT_SLOTS: u32 = 32;
/// The SPI flash's erase sector (`spi_flash::SECTOR`).
pub const SECTOR_BYTES: u32 = 4096;
/// A slot: two sectors, 22 hours of minutes. (Three, room for the whole
/// history, up to 0.11.3-rc.4, when a checkpoint held all the phone
/// hadn't fetched.)
pub const SLOT_BYTES: u32 = 2 * SECTOR_BYTES;

/// Whether a checkpoint is due as the clock reaches `minute` (UTC minutes
/// since 1970).
pub fn checkpoint_due(minute: i64) -> bool {
    minute.rem_euclid(CHECKPOINT_MINUTES) == 0
}

/// The slot (of [`CHECKPOINT_SLOTS`]) for a checkpoint whose newest minute
/// is `newest`: the next one in turn every [`CHECKPOINT_MINUTES`], so a
/// save never overwrites the checkpoint before it (unless the clock moved
/// back by a multiple of the slots' span, when it's a few minutes older).
/// From the minute rather than a counter, which would take RAM.
pub fn checkpoint_slot(newest: i64) -> u32 {
    newest
        .div_euclid(CHECKPOINT_MINUTES)
        .rem_euclid(i64::from(CHECKPOINT_SLOTS)) as u32
}

/// How much a save of `minutes` erases: the record, to whole sectors.
pub fn erase_bytes(minutes: u16) -> u32 {
    ((HEADER_BYTES + usize::from(minutes) * SAMPLE_BYTES) as u32).next_multiple_of(SECTOR_BYTES)
}

/// Whether a checkpoint found in its slot, as of `as_of` (see
/// [`Header::as_of`]), was saved by a clock that was ahead, as a record
/// just saved as of `saved` shows: it claims to be the newer of the two,
/// and no record is newer than the one just saved.
///
/// The clock was ahead (a phone's that was wrong, since put right, taking
/// the watch's with it both times), and is back where the checkpoint is
/// in the future. Such a checkpoint is retired at the next save (see
/// `system_off::save`), as a boot would otherwise take it for the newest
/// ([`newer_checkpoint`] goes by the dates):
///
/// - with the clock unknown (after System OFF), whenever that is;
/// - with the clock known (after a crash), while it's dated no more than
///   the allowance ahead of the clock: in the minute or so before the
///   clock reaches each such checkpoint's date, as the newest real one is
///   then dated before it. With one every [`CHECKPOINT_MINUTES`] from the
///   time the clock was ahead, that's any minute of the clock's catching
///   up, the hour's worth that the slots hold. Restored, it would put
///   back the minutes from before the clock was put right, and lose the
///   ones since that the log doesn't have yet.
///
/// A record of the same minute is no newer (and may be this very save's).
pub fn from_a_clock_ahead(as_of: u32, saved: u32) -> bool {
    as_of > saved
}

/// Whether a checkpoint saved as of `as_of` (see [`Header::as_of`]), whose
/// samples check out, is a better one to restore than `best` (the as-of
/// of the best found so far, if any):
///
/// - newer than `best`, so the newest wins (a tie keeps the first);
/// - newer than the planned record (`floor`, its as-of, fresh or not; see
///   [`as_of_any`]): the planned record was saved after every checkpoint
///   of the run before it, so an older checkpoint is from before that
///   update or System OFF, which the planned record has carried on (and
///   the phone has fetched, if it's been retired). Unless the planned
///   record is itself dated ahead of a known clock: then it was saved by
///   a clock that was ahead (a phone's that was wrong, since put right),
///   and says nothing of the checkpoints saved since, all of them dated
///   before it. Held to it, none would be restored after a crash until
///   the clock caught up with that date, days perhaps (a dev kit's
///   planned record from a test, 10 days ahead, did just that). The cost
///   of not holding to it: until the run's first checkpoint, a couple of
///   minutes at most, a crash restores one from before that reset, if
///   it's under a day old, whose minutes the log has anyway and whose
///   steps today are from then;
/// - if the clock is known (`now`, UTC minutes since 1970: after a crash,
///   it's resumed), not ahead of it (it was saved before the reset, as of
///   the minute after its newest, and the clock resumes to within about a
///   second of where it was), nor a day old or more: no build's history
///   ever held minutes that old. Before the clock is known (after a
///   power-on), any is, as with the planned record.
pub fn newer_checkpoint(
    as_of: u32,
    best: Option<u32>,
    floor: Option<u32>,
    now: Option<i64>,
) -> bool {
    let as_of_minute = i64::from(as_of);
    // With the checkpoints' own allowance for a clock resumed a little
    // behind.
    let floor = floor.filter(|&floor| now.is_none_or(|now| i64::from(floor) <= now + 2));
    best.is_none_or(|best| as_of > best)
        && floor.is_none_or(|floor| as_of > floor)
        && now.is_none_or(|now| as_of_minute <= now + 2 && as_of_minute > now - MAX_MINUTES as i64)
}
