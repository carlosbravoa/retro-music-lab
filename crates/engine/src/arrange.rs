//! Song structure: sections as blocks of bars that can be reordered,
//! duplicated and unrolled, plus one-click variations of a bar range.

use crate::theory::Key;
use score::{Automation, Note, Section, Song, Tick, TimeSig};

fn range_ticks(song: &Song, bars: (u32, u32)) -> (Tick, Tick) {
    (song.tick_of_bar(bars.0.max(1)), song.tick_of_bar(bars.1.max(bars.0) + 1))
}

/// Shift the notes, tempo changes and lane points at or after `at` by
/// `delta` ticks (a negative shift drops nothing: the caller removed what
/// it overwrites).
fn shift_ticks(song: &mut Song, at: Tick, delta: i64) {
    for t in &mut song.tracks {
        for n in &mut t.notes {
            if n.start >= at {
                n.start = (n.start as i64 + delta).max(0) as Tick;
            }
        }
    }
    for tc in &mut song.tempos {
        if tc.tick >= at && tc.tick > 0 {
            tc.tick = (tc.tick as i64 + delta).max(0) as Tick;
        }
    }
    for a in &mut song.automation {
        for p in &mut a.points {
            if p.0 >= at {
                p.0 = (p.0 as i64 + delta).max(0) as Tick;
            }
        }
    }
}

/// Sections starting at or after written bar `at_bar` move by `dbars`;
/// one that spans it grows or shrinks.
fn shift_section_bars(song: &mut Song, at_bar: u32, dbars: i64) {
    let at_bar = at_bar as i64;
    for s in &mut song.sections {
        if s.start_bar as i64 >= at_bar {
            s.start_bar = (s.start_bar as i64 + dbars).max(1) as u32;
            s.end_bar = (s.end_bar as i64 + dbars).max(1) as u32;
        } else if s.end_bar as i64 >= at_bar {
            s.end_bar = (s.end_bar as i64 + dbars).max(s.start_bar as i64) as u32;
        }
    }
}

/// Insert `count` empty bars before `at_bar` (1-based). They continue the
/// signature of the bar before them (at bar 1, bar 1's); a TIME line at
/// `at_bar` moves on with its bar.
pub fn insert_bars(song: &mut Song, at_bar: u32, count: u32) {
    let sig = song.sig_at_bar(at_bar.max(2) - 1);
    insert_bars_of(song, at_bar, &vec![sig; count as usize]);
}

/// Insert empty bars of these signatures before `at_bar`.
fn insert_bars_of(song: &mut Song, at_bar: u32, sigs: &[TimeSig]) {
    let at_bar = at_bar.max(1);
    let at = song.tick_of_bar(at_bar);
    let total: Tick = sigs.iter().map(|s| s.bar_ticks()).sum();
    shift_ticks(song, at, total as i64);
    shift_section_bars(song, at_bar, sigs.len() as i64);
    song.splice_bars(at_bar, 0, sigs);
}

/// Delete the bars (inclusive), closing the gap; the bars after keep their
/// signatures (a TIME line inside the range goes with it).
pub fn delete_bars(song: &mut Song, bars: (u32, u32)) {
    let (lo, hi) = range_ticks(song, bars);
    for t in &mut song.tracks {
        t.notes.retain(|n| n.start < lo || n.start >= hi);
    }
    song.tempos.retain(|tc| tc.tick == 0 || tc.tick < lo || tc.tick >= hi);
    for a in &mut song.automation {
        a.points.retain(|p| p.0 < lo || p.0 >= hi);
    }
    song.sections.retain(|s| !(s.start_bar >= bars.0 && s.end_bar <= bars.1));
    let (first, last) = (bars.0.max(1), bars.1.max(bars.0.max(1)));
    shift_ticks(song, hi, -((hi - lo) as i64));
    // a section losing some of its bars keeps the others
    let n = last - first + 1;
    for s in &mut song.sections {
        let start = if s.start_bar > last { s.start_bar - n } else { s.start_bar.min(first) };
        let end = if s.end_bar > last { s.end_bar - n } else if s.end_bar >= first { first - 1 } else { s.end_bar };
        s.start_bar = start.max(1);
        s.end_bar = end.max(s.start_bar);
    }
    song.splice_bars(first, last - first + 1, &[]);
    song.sort_all();
}

/// Copy the notes of all tracks in `bars` so that they start at `to_bar`,
/// inserting room first (later material moves right). The copies keep the
/// signatures of the bars they copy.
pub fn duplicate_bars(song: &mut Song, bars: (u32, u32), to_bar: u32) {
    let (lo, hi) = range_ticks(song, bars);
    let copies: Vec<Vec<Note>> = song
        .tracks
        .iter()
        .map(|t| t.notes.iter().filter(|n| n.start >= lo && n.start < hi).cloned().collect())
        .collect();
    let auto_copies: Vec<Vec<(Tick, f32)>> = song.automation.iter().map(|a| a.points.iter().filter(|p| p.0 >= lo && p.0 < hi).copied().collect()).collect();
    let sigs: Vec<TimeSig> = (bars.0.max(1)..=bars.1.max(bars.0.max(1))).map(|b| song.sig_at_bar(b)).collect();
    insert_bars_of(song, to_bar, &sigs);
    let dest = song.tick_of_bar(to_bar.max(1));
    for (a, pts) in song.automation.iter_mut().zip(auto_copies) {
        a.points.extend(pts.into_iter().map(|(t, v)| (t - lo + dest, v)));
        a.points.sort_by_key(|p| p.0);
        a.points.dedup_by_key(|p| p.0);
    }
    for (t, notes) in song.tracks.iter_mut().zip(copies) {
        for mut n in notes {
            n.start = n.start - lo + dest;
            t.notes.push(n);
        }
    }
    song.sort_all();
}

/// The length of the song's pickup: bar 1 when it is shorter than bar 2
/// and bar 2 starts a TIME line (0 without one).
pub fn pickup_ticks(song: &Song) -> Tick {
    if song.time_changes.first().is_some_and(|c| c.bar == 2) && song.bar_ticks(1) < song.bar_ticks(2) {
        song.bar_ticks(1)
    } else {
        0
    }
}

/// Make bar 1 a pickup of `ticks` (0: no pickup). Without one a bar of
/// that length is put in front (everything moves later by it, sections and
/// TIME lines one bar on); with one it is resized, the music moving with
/// its end so the upbeat stays an upbeat (notes that would start before
/// the song are dropped); 0 deletes it with its notes. The pickup must be
/// shorter than the bar after it and a whole number of sixteenths.
pub fn set_pickup(song: &mut Song, ticks: Tick) -> Result<(), String> {
    let old = pickup_ticks(song);
    if ticks == old {
        return Ok(());
    }
    if ticks == 0 {
        delete_bars(song, (1, 1));
        return Ok(());
    }
    let full = if old > 0 { song.bar_ticks(2) } else { song.bar_ticks(1) };
    if ticks >= full {
        return Err(format!("a pickup is shorter than a bar of {}", if old > 0 { song.sig_at_bar(2) } else { song.time_sig }));
    }
    let sig = TimeSig::of_length(ticks).ok_or("a pickup is a whole number of sixteenths")?;
    if old == 0 {
        insert_bars_of(song, 1, &[sig]);
        return Ok(());
    }
    let delta = ticks as i64 - old as i64;
    if delta < 0 {
        let cut = (-delta) as Tick;
        for t in &mut song.tracks {
            t.notes.retain(|n| n.start >= cut);
        }
        song.tempos.retain(|tc| tc.tick == 0 || tc.tick >= cut);
        for a in &mut song.automation {
            a.points.retain(|p| p.0 >= cut);
        }
    }
    shift_ticks(song, 0, delta);
    song.time_sig = sig;
    song.sort_all();
    Ok(())
}

/// One stretch of the written timeline and where it plays: one pass of a
/// repeated section, one appearance of a section in the play order, a
/// stretch outside repeats, or (with a play order) a stretch that is not
/// played and is only shown after the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// Written range, `hi` exclusive; `Tick::MAX` for the open stretch
    /// after the last repeat (no play order).
    pub lo: Tick,
    pub hi: Tick,
    /// Where it starts on the played (and drawn) time axis.
    pub at: Tick,
    /// Which pass of its section this is (0 = the first time it plays) and
    /// how many times the section plays in the whole song.
    pub pass: u32,
    pub passes: u32,
    /// Semitones the play order adds to this pass (`Chorus+2`), on top of
    /// the section's own `transpose=`; drums are never moved.
    pub transpose: i8,
    /// Index into `song.sections` (None: bars outside sections).
    pub section: Option<usize>,
    /// Index of the PLAY entry (None without a play order).
    pub entry: Option<usize>,
    /// False: not in the play order, drawn after the end, never heard.
    pub played: bool,
}

impl Segment {
    pub fn len(&self) -> Tick {
        self.hi - self.lo
    }

    pub fn is_empty(&self) -> bool {
        self.hi <= self.lo
    }

    /// The written tick holds in this segment.
    pub fn contains(&self, src: Tick) -> bool {
        src >= self.lo && src < self.hi
    }

    /// Where written tick `src` (inside it) plays.
    pub fn played_at(&self, src: Tick) -> Tick {
        self.at + (src - self.lo)
    }

    /// Played tick just after its end.
    pub fn end(&self) -> Tick {
        self.at.saturating_add(self.len())
    }
}

/// The one mapping between written time and played time. The song is
/// written (and edited) in written ticks; a section with `repeat=2` plays
/// its bars twice and everything after it plays later, and a `## PLAY`
/// order plays the sections in its order, some several times, some
/// transposed, some not at all. Playback ([`played_song`], so the
/// sequencer, the WAV, audio and NSF exports, the MIDI export and the MIDI
/// device), the roll, the grid, the transport, seeks, loops and recording
/// all convert through here.
///
/// Without a play order: played time at a stretch boundary is the end of
/// every pass of the stretch before it, so `to_played(section end)` is
/// after the last pass and a loop over a repeated section plays all its
/// passes. With one, the played song is the order's segments back to back,
/// followed on the drawn axis by the written stretches the order leaves
/// out (`played: false`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepeatMap {
    /// Empty: no repeats and no order, played time is written time.
    segs: Vec<Segment>,
    /// The song has a play order (that names at least one section).
    order: bool,
    /// With an order: where the played song ends (the unplayed stretches
    /// are drawn from here on).
    end: Tick,
}

/// The written end of `song`: its last note's bar or its last section's,
/// whichever is later.
fn written_end(song: &Song) -> Tick {
    let notes = match song.end_tick() {
        0 => 0,
        end => song.tick_of_bar(song.bar_at(end - 1) + 1),
    };
    let secs = song.sections.iter().map(|s| song.tick_of_bar(s.end_bar.max(s.start_bar) + 1)).max().unwrap_or(0);
    notes.max(secs)
}

impl RepeatMap {
    /// The map for the song's play order, else its repeated sections. A
    /// repeated section that overlaps an earlier repeated one is played once.
    pub fn new(song: &Song) -> RepeatMap {
        let order = song.play_order();
        if !order.is_empty() {
            return RepeatMap::with_order(song, &order);
        }
        let mut reps: Vec<(Tick, Tick, u32, usize)> = song
            .sections
            .iter()
            .enumerate()
            .filter(|(_, s)| s.repeat > 1 && s.end_bar >= s.start_bar)
            .map(|(i, s)| (song.tick_of_bar(s.start_bar.max(1)), song.tick_of_bar(s.end_bar.max(s.start_bar) + 1), s.repeat.min(64), i))
            .collect();
        if reps.is_empty() {
            return RepeatMap::default();
        }
        reps.sort_by_key(|r| r.0);
        let (mut segs, mut cursor, mut at) = (Vec::new(), 0, 0);
        let seg = |lo, hi, at, pass, passes, section| Segment { lo, hi, at, pass, passes, transpose: 0, section, entry: None, played: true };
        for (lo, hi, times, si) in reps {
            if lo < cursor || hi <= lo {
                continue;
            }
            if lo > cursor {
                segs.push(seg(cursor, lo, at, 0, 1, None));
                at += lo - cursor;
            }
            for k in 0..times {
                segs.push(seg(lo, hi, at, k, times, Some(si)));
                at += hi - lo;
            }
            cursor = hi;
        }
        segs.push(seg(cursor, Tick::MAX, at, 0, 1, None));
        RepeatMap { segs, order: false, end: 0 }
    }

    /// The map of a play order ((section, transpose, times) per entry).
    fn with_order(song: &Song, order: &[(usize, i8, u32)]) -> RepeatMap {
        let range = |si: usize| {
            let s = &song.sections[si];
            (song.tick_of_bar(s.start_bar.max(1)), song.tick_of_bar(s.end_bar.max(s.start_bar) + 1))
        };
        let reps = |si: usize| song.sections[si].repeat.clamp(1, 64);
        // how many times each section plays in all
        let mut total = vec![0u32; song.sections.len()];
        for &(si, _, times) in order {
            total[si] += times.min(score::PlayEntry::MAX_TIMES) * reps(si);
        }
        let mut seen = vec![0u32; song.sections.len()];
        let (mut segs, mut at) = (Vec::new(), 0);
        for (ei, &(si, tr, times)) in order.iter().enumerate() {
            let (lo, hi) = range(si);
            if hi <= lo {
                continue;
            }
            for _ in 0..times.min(score::PlayEntry::MAX_TIMES) * reps(si) {
                segs.push(Segment { lo, hi, at, pass: seen[si], passes: total[si], transpose: tr, section: Some(si), entry: Some(ei), played: true });
                seen[si] += 1;
                at += hi - lo;
            }
        }
        let end = at;
        // what the order leaves out, in written order, one segment per
        // section or stretch between sections
        let played: Vec<(Tick, Tick)> = order.iter().map(|&(si, _, _)| range(si)).collect();
        let mut cuts: Vec<Tick> = vec![0, written_end(song)];
        for s in &song.sections {
            cuts.push(song.tick_of_bar(s.start_bar.max(1)));
            cuts.push(song.tick_of_bar(s.end_bar.max(s.start_bar) + 1));
        }
        cuts.retain(|t| *t <= written_end(song));
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let (lo, hi) = (w[0], w[1]);
            if hi <= lo || played.iter().any(|&(a, b)| lo >= a && hi <= b) {
                continue;
            }
            let section = song.sections.iter().position(|s| song.tick_of_bar(s.start_bar.max(1)) <= lo && song.tick_of_bar(s.end_bar.max(s.start_bar) + 1) >= hi);
            segs.push(Segment { lo, hi, at, pass: 0, passes: 0, transpose: 0, section, entry: None, played: false });
            at += hi - lo;
        }
        RepeatMap { segs, order: true, end }
    }

    /// No section repeats and no play order: both timelines are the same.
    pub fn is_identity(&self) -> bool {
        self.segs.is_empty()
    }

    /// The song has a play order.
    pub fn has_order(&self) -> bool {
        self.order
    }

    /// Every segment, in played order (with an order the unplayed ones last).
    pub fn segments(&self) -> &[Segment] {
        &self.segs
    }

    /// With a play order, where the played song ends (None without one:
    /// the song ends after its last note as written out).
    pub fn played_end(&self) -> Option<Tick> {
        self.order.then_some(self.end)
    }

    /// The segment playing (or drawn) at played tick `played`.
    pub fn segment_at(&self, played: Tick) -> Option<&Segment> {
        let i = self.segs.partition_point(|s| s.at <= played).checked_sub(1)?;
        self.segs.get(i)
    }

    /// The first segment (in played order) holding written tick `src`.
    fn first_holding(&self, src: Tick) -> Option<&Segment> {
        self.segs.iter().filter(|s| s.contains(src)).min_by_key(|s| s.at)
    }

    /// Where `src` plays the first time (with an order, where it is drawn
    /// when the order leaves it out; past the written end, after the drawn
    /// end).
    pub fn to_played(&self, src: Tick) -> Tick {
        if self.segs.is_empty() {
            return src;
        }
        if let Some(s) = self.first_holding(src) {
            return s.played_at(src);
        }
        // with an order: the written end or beyond
        let last = self.segs.last().map(|s| (s.end(), s.hi)).unwrap_or((0, 0));
        let wend = self.segs.iter().map(|s| s.hi).max().unwrap_or(0);
        if let Some(s) = self.segs.iter().filter(|s| s.hi == src).min_by_key(|s| s.at) {
            return s.end();
        }
        last.0 + src.saturating_sub(wend)
    }

    /// Where `src` plays, choosing the pass the played tick `near` is in
    /// when that pass holds it, else the first pass at or after `near`,
    /// else the first; None when it is never played (left out of the order).
    pub fn to_played_near(&self, src: Tick, near: Tick) -> Option<Tick> {
        if self.segs.is_empty() {
            return Some(src);
        }
        if let Some(s) = self.segment_at(near).filter(|s| s.played && s.contains(src)) {
            return Some(s.played_at(src));
        }
        let start = self.segment_at(near).map(|s| s.at).unwrap_or(0);
        let mut copies = self.segs.iter().filter(|s| s.played && s.contains(src));
        let first = copies.clone().min_by_key(|s| s.at).map(|s| s.played_at(src));
        copies.find(|s| s.at >= start).map(|s| s.played_at(src)).or(first)
    }

    /// The played range a written loop `lo..hi` covers, starting in the pass
    /// at or after played tick `near` and running on through the segments
    /// that follow it in both timelines. Without an order, as before
    /// (`to_played` of both ends: a repeated section's passes all loop).
    /// None when the start is never played.
    pub fn loop_range(&self, lo: Tick, hi: Tick, near: Tick) -> Option<(Tick, Tick)> {
        if !self.order {
            return Some((self.to_played(lo), self.to_played(hi)));
        }
        let a = self.to_played_near(lo, near)?;
        let mut i = self.segs.partition_point(|s| s.at <= a).checked_sub(1)?;
        let mut end = self.segs[i].played_at(hi.min(self.segs[i].hi));
        while hi > self.segs[i].hi {
            match self.segs.get(i + 1) {
                Some(n) if n.played && n.lo == self.segs[i].hi && n.at == self.segs[i].end() => {
                    i += 1;
                    end = n.played_at(hi.min(n.hi));
                }
                _ => break,
            }
        }
        Some((a, end.max(a + 1)))
    }

    /// How many times the bar holding `src` plays (1 outside repeats, 0
    /// when an order leaves it out).
    pub fn passes(&self, src: Tick) -> u32 {
        if self.segs.is_empty() {
            return 1;
        }
        self.segs.iter().filter(|s| s.played && s.contains(src)).count() as u32
    }

    /// Every drawn tick of `src`, first pass first (with an order, its
    /// unplayed place after the end too).
    pub fn copies(&self, src: Tick) -> impl Iterator<Item = Tick> + '_ {
        self.copies_in(src).map(|(t, _)| t)
    }

    /// [`RepeatMap::copies`] with the segment of each.
    pub fn copies_in(&self, src: Tick) -> Box<dyn Iterator<Item = (Tick, &Segment)> + '_> {
        if self.segs.is_empty() {
            return Box::new(std::iter::once((src, &IDENTITY)));
        }
        Box::new(self.segs.iter().filter(move |s| s.contains(src)).map(move |s| (s.played_at(src), s)))
    }

    /// The written tick that plays at `played`, and which pass of its
    /// section it is (0 = first).
    pub fn to_source(&self, played: Tick) -> (Tick, u32) {
        match self.segment_at(played) {
            None => (played, 0),
            Some(s) => {
                // past the drawn end of an order: its last written tick
                let off = if self.order { (played - s.at).min(s.len()) } else { played - s.at };
                (s.lo + off, s.pass)
            }
        }
    }

    /// The repeated stretches without an order as (written start, written
    /// end, passes), for drawing the ghost copies.
    pub fn repeats(&self) -> impl Iterator<Item = (Tick, Tick, u32)> + '_ {
        self.segs.iter().filter(|s| !self.order && s.passes > 1 && s.pass == 0).map(|s| (s.lo, s.hi, s.passes))
    }
}

/// The segment of an identity map (written time is played time).
static IDENTITY: Segment = Segment { lo: 0, hi: Tick::MAX, at: 0, pass: 0, passes: 1, transpose: 0, section: None, entry: None, played: true };

/// The song as it plays: every repeated section written out `repeat` times
/// (notes, tempo changes and automation copied; later material moved), with
/// `repeat=1` everywhere; with a play order, the order's sections back to
/// back (see [`played_song_of_order`]). Without either, a plain copy.
pub fn played_song(song: &Song) -> Song {
    let map = RepeatMap::new(song);
    let mut out = song.clone();
    if map.is_identity() {
        return out;
    }
    if map.has_order() {
        return played_song_of_order(song, &map);
    }
    for t in &mut out.tracks {
        t.notes = t.notes.iter().flat_map(|n| map.copies(n.start).map(move |s| Note { start: s, ..n.clone() })).collect();
    }
    out.tempos = song.tempos.iter().flat_map(|tc| map.copies(tc.tick).map(move |t| score::TempoChange { tick: t, ..*tc })).collect();
    for a in &mut out.automation {
        a.points = a.points.iter().flat_map(|&(t, v)| map.copies(t).map(move |p| (p, v))).collect();
        a.points.sort_by_key(|p| p.0);
    }
    played_time_map(song, &map, &mut out);
    let mut sections = std::mem::take(&mut out.sections);
    for s in &mut sections {
        let lo = map.to_played(song.tick_of_bar(s.start_bar.max(1)));
        let hi = map.to_played(song.tick_of_bar(s.end_bar.max(s.start_bar) + 1));
        s.start_bar = out.bar_at(lo);
        s.end_bar = out.bar_at(hi).saturating_sub(1).max(s.start_bar);
        s.repeat = 1;
    }
    out.sections = sections;
    out.sort_all();
    out
}

/// The played song of a play order: each played segment's notes, tempo
/// changes and lane points copied to where it plays; the tempo and every
/// lane's level set again where a segment jumps to another place in the
/// written song; one section per pass (its `transpose=` plus the entry's,
/// its key and sound swaps; later passes named "Chorus 2", "Chorus 3");
/// no play order. Bars the order leaves out are gone.
fn played_song_of_order(song: &Song, map: &RepeatMap) -> Song {
    let mut out = song.clone();
    out.play.clear();
    out.comments.retain(|(a, _)| *a != score::CommentAnchor::Play);
    let segs: Vec<&Segment> = map.segments().iter().filter(|s| s.played).collect();
    for t in &mut out.tracks {
        t.notes = segs.iter().flat_map(|s| t.notes.iter().filter(|n| s.contains(n.start)).map(move |n| Note { start: s.played_at(n.start), ..n.clone() })).collect();
    }
    // tempo: the changes inside each segment, and the written tempo again
    // where a segment starts somewhere the previous one did not lead to
    let mut tempos: Vec<score::TempoChange> = vec![score::TempoChange { tick: 0, bpm: song.bpm_at(segs.first().map(|s| s.lo).unwrap_or(0)) }];
    let mut prev_hi: Option<Tick> = None;
    for s in &segs {
        if prev_hi != Some(s.lo) && s.at > 0 {
            let bpm = song.bpm_at(s.lo);
            if tempos.last().map(|t| t.bpm) != Some(bpm) {
                tempos.push(score::TempoChange { tick: s.at, bpm });
            }
        }
        for tc in song.tempos.iter().filter(|tc| tc.tick > 0 && s.contains(tc.tick)) {
            tempos.retain(|t| t.tick != s.played_at(tc.tick));
            tempos.push(score::TempoChange { tick: s.played_at(tc.tick), bpm: tc.bpm });
        }
        prev_hi = Some(s.hi);
    }
    tempos.sort_by_key(|t| t.tick);
    out.tempos = tempos;
    out.tempo_attrs.clear();
    for (a, src) in out.automation.iter_mut().zip(&song.automation) {
        let mut pts: Vec<(Tick, f32)> = Vec::new();
        let mut prev_hi: Option<Tick> = None;
        for (k, s) in segs.iter().enumerate() {
            // a jump: the lane's level at the segment's written start, and
            // at the end of the one before (so nothing slides across it)
            if prev_hi != Some(s.lo) && !src.points.is_empty() {
                if let (Some(ph), Some(p)) = (prev_hi, k.checked_sub(1).map(|j| segs[j])) {
                    if let Some(v) = Automation::value_at(&src.points, ph.saturating_sub(1)) {
                        pts.push((p.end().saturating_sub(1), v));
                    }
                }
                if let Some(v) = Automation::value_at(&src.points, s.lo) {
                    pts.push((s.at, v));
                }
            }
            pts.extend(src.points.iter().filter(|p| s.contains(p.0)).map(|&(t, v)| (s.played_at(t), v)));
            prev_hi = Some(s.hi);
        }
        pts.sort_by_key(|p| p.0);
        pts.dedup_by(|b, a| a.0 == b.0);
        a.points = pts;
        a.point_comments.clear();
    }
    out.automation.retain(|a| !a.points.is_empty());
    played_time_map(song, map, &mut out);
    let mut seen: Vec<u32> = vec![0; song.sections.len()];
    out.sections = segs
        .iter()
        .filter_map(|s| {
            let si = s.section?;
            let sec = &song.sections[si];
            seen[si] += 1;
            let start_bar = out.bar_at(s.at);
            Some(Section {
                name: if seen[si] == 1 { sec.name.clone() } else { format!("{} {}", sec.name, seen[si]) },
                start_bar,
                end_bar: out.bar_at(s.end()).saturating_sub(1).max(start_bar),
                repeat: 1,
                transpose: (sec.transpose as i32 + s.transpose as i32).clamp(-48, 48) as i8,
                comments: if seen[si] == 1 { sec.comments.clone() } else { Default::default() },
                ..sec.clone()
            })
        })
        .collect();
    out.sort_all();
    out
}

/// The played song's bar map: each played segment brings the signatures
/// of its written bars (segments start and end on bar lines).
fn played_time_map(song: &Song, map: &RepeatMap, out: &mut Song) {
    if !song.has_time_changes() {
        return;
    }
    let mut changes: Vec<(Tick, TimeSig)> = Vec::new();
    for s in map.segments().iter().filter(|s| s.played) {
        changes.push((s.at, song.sig_at(s.lo)));
        for c in &song.time_changes {
            let t = song.tick_of_bar(c.bar);
            if t > s.lo && t < s.hi {
                changes.push((s.played_at(t), c.sig));
            }
        }
    }
    changes.sort_by_key(|c| c.0);
    out.set_time_map_from_ticks(song.time_sig, &changes);
}

/// Replace `repeat=n` markers and the play order by actual copies: the
/// written song becomes what plays ([`played_song`]); each section then
/// covers all its copies (with an order, each pass is a section).
pub fn unroll_repeats(song: &mut Song) {
    *song = played_song(song);
}

/// Start a play order from the sections as they stand, so nothing changes
/// in what plays: every section once, in written order. Stretches with
/// notes outside every section get a section of their own ("Bars 5-8"),
/// and a section whose name an earlier one already has is renamed ("Chorus
/// (2)"), since the order names sections. Returns what it added or renamed.
pub fn order_from_sections(song: &mut Song) -> Vec<String> {
    let mut said = Vec::new();
    let last_bar = (if song.end_tick() == 0 { 0 } else { song.bar_at(song.end_tick() - 1) }).max(song.sections.iter().map(|s| s.end_bar).max().unwrap_or(0));
    // bars with notes outside every section become sections
    let covered = |s: &Song, bar: u32| s.sections.iter().any(|x| bar >= x.start_bar && bar <= x.end_bar);
    let has_notes = |s: &Song, bar: u32| {
        let (lo, hi) = (s.tick_of_bar(bar), s.tick_of_bar(bar + 1));
        s.tracks.iter().any(|t| t.notes.iter().any(|n| n.start >= lo && n.start < hi))
    };
    let mut bar = 1;
    while bar <= last_bar {
        if covered(song, bar) {
            bar += 1;
            continue;
        }
        let start = bar;
        while bar <= last_bar && !covered(song, bar) {
            bar += 1;
        }
        let end = bar - 1;
        if (start..=end).any(|b| has_notes(song, b)) {
            let name = if start == end { format!("Bar {start}") } else { format!("Bars {start}-{end}") };
            said.push(format!("added section {name}"));
            song.sections.push(Section { name, start_bar: start, end_bar: end, repeat: 1, ..Default::default() });
        }
    }
    song.sort_all();
    for i in 0..song.sections.len() {
        if song.sections[..i].iter().any(|x| x.name == song.sections[i].name) {
            let base = song.sections[i].name.clone();
            let name = (2..).map(|k| format!("{base} ({k})")).find(|n| !song.sections.iter().any(|x| &x.name == n)).unwrap_or(base.clone());
            said.push(format!("renamed the second {base} to {name}"));
            song.sections[i].name = name;
        }
    }
    song.play = song.sections.iter().map(|x| score::PlayEntry::new(x.name.clone())).collect();
    said
}

/// Rename section `i`, and the play order's entries that name it.
pub fn rename_section(song: &mut Song, i: usize, name: &str) {
    let Some(old) = song.sections.get(i).map(|s| s.name.clone()) else { return };
    // entries name the first section of a name: only follow it when this is that one
    if song.sections.iter().position(|s| s.name == old) == Some(i) {
        for e in song.play.iter_mut().filter(|e| e.name == old) {
            e.name = name.to_string();
        }
    }
    song.sections[i].name = name.to_string();
}

/// Drop the play order's entries naming section `name` (it is gone); an
/// order left empty is no order.
pub fn forget_section_in_order(song: &mut Song, name: &str) {
    if song.sections.iter().any(|s| s.name == name) {
        return;
    }
    song.play.retain(|e| e.name != name);
}

/// Rebuild the timeline so sections play in `order` (indices into `song.sections`).
/// Bars not covered by any section keep their place relative to the preceding section.
pub fn reorder_sections(song: &mut Song, order: &[usize]) {
    if order.len() != song.sections.len() || song.sections.is_empty() {
        return;
    }
    let mut blocks: Vec<(Section, Vec<Vec<Note>>)> = Vec::new();
    let mut sorted = song.sections.clone();
    sorted.sort_by_key(|s| s.start_bar);
    for &i in order {
        let s = song.sections[i].clone();
        let (lo, hi) = range_ticks(song, (s.start_bar, s.end_bar));
        let notes = song.tracks.iter().map(|t| t.notes.iter().filter(|n| n.start >= lo && n.start < hi).cloned().collect()).collect();
        blocks.push((s, notes));
    }
    // material outside any section stays at the front, in its original order
    let covered = |n: &Note| sorted.iter().any(|s| n.start >= song.tick_of_bar(s.start_bar) && n.start < song.tick_of_bar(s.end_bar + 1));
    let mut loose: Vec<Vec<Note>> = song.tracks.iter().map(|t| t.notes.iter().filter(|n| !covered(n)).cloned().collect()).collect();
    let loose_end = loose.iter().flatten().map(|n| n.end()).max().unwrap_or(0);
    // the loose bars keep their signatures, each block brings its own
    let loose_bars = if loose_end == 0 { 0 } else { song.bar_at(loose_end - 1) };
    let mut sigs: Vec<TimeSig> = (1..=loose_bars).map(|b| song.sig_at_bar(b)).collect();
    let mut cursor = song.tick_of_bar(loose_bars + 1);
    let mut new_sections = Vec::new();
    for (sec, notes) in blocks {
        let (lo, hi) = song.bars_ticks(sec.start_bar, sec.end_bar);
        for (ti, ns) in notes.into_iter().enumerate() {
            for mut n in ns {
                n.start = n.start - lo + cursor;
                loose[ti].push(n);
            }
        }
        let start_bar = sigs.len() as u32 + 1;
        sigs.extend((sec.start_bar..=sec.end_bar).map(|b| song.sig_at_bar(b)));
        new_sections.push(Section { start_bar, end_bar: sigs.len() as u32, ..sec });
        cursor += hi - lo;
    }
    for (t, ns) in song.tracks.iter_mut().zip(loose) {
        t.notes = ns;
    }
    song.sections = new_sections;
    if song.has_time_changes() {
        let n = sigs.len() as u32;
        song.splice_bars(1, n, &sigs);
    }
    song.sort_all();
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Variation {
    /// Chromatic semitones.
    Transpose(i32),
    /// Scale steps (needs a key; falls back to chromatic thirds).
    Diatonic(i32),
    Octave(i32),
    /// Mirror pitches around the range's centre, snapped to the key.
    Invert,
    /// Drop notes that start off the beat (keeps every quarter).
    Thin,
    /// Reverse the order of notes in time.
    Retrograde,
    /// Velocity accent on beats, softer elsewhere.
    Accent,
}

pub const VARIATIONS: [(&str, Variation); 9] = [
    ("Up a 3rd (diatonic)", Variation::Diatonic(2)),
    ("Down a 3rd (diatonic)", Variation::Diatonic(-2)),
    ("Octave up", Variation::Octave(1)),
    ("Octave down", Variation::Octave(-1)),
    ("Transpose +2", Variation::Transpose(2)),
    ("Invert", Variation::Invert),
    ("Thin out", Variation::Thin),
    ("Retrograde", Variation::Retrograde),
    ("Accent beats", Variation::Accent),
];

/// Apply a variation to one track's notes inside `bars`.
pub fn vary(song: &mut Song, track: usize, bars: (u32, u32), v: Variation, key: Option<&Key>) {
    let (lo, hi) = range_ticks(song, bars);
    let Some(t) = song.tracks.get_mut(track) else { return };
    let beat = score::PPQ as Tick;
    let in_range = |n: &Note| n.start >= lo && n.start < hi;
    match v {
        Variation::Transpose(s) => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.pitch = (n.pitch as i32 + s).clamp(0, 127) as u8;
            }
        }
        Variation::Octave(o) => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.pitch = (n.pitch as i32 + 12 * o).clamp(0, 127) as u8;
            }
        }
        Variation::Diatonic(steps) => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.pitch = match key {
                    Some(k) => k.step(k.snap(n.pitch), steps),
                    None => (n.pitch as i32 + steps * 2).clamp(0, 127) as u8,
                };
            }
        }
        Variation::Invert => {
            let sel: Vec<u8> = t.notes.iter().filter(|n| in_range(n)).map(|n| n.pitch).collect();
            if sel.is_empty() {
                return;
            }
            let centre = (sel.iter().map(|p| *p as i32).sum::<i32>() as f32 / sel.len() as f32).round() as i32;
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                let p = (2 * centre - n.pitch as i32).clamp(0, 127) as u8;
                n.pitch = key.map(|k| k.snap(p)).unwrap_or(p);
            }
        }
        Variation::Thin => t.notes.retain(|n| !in_range(n) || n.start % beat == 0),
        Variation::Retrograde => {
            let mut sel: Vec<&mut Note> = t.notes.iter_mut().filter(|n| in_range(n)).collect();
            let starts: Vec<Tick> = sel.iter().map(|n| n.start).collect();
            let ends: Vec<Tick> = sel.iter().map(|n| n.end()).collect();
            let m = sel.len();
            for (i, n) in sel.iter_mut().enumerate() {
                // note i takes the mirrored slot of note m-1-i
                let j = m - 1 - i;
                n.start = lo + (hi - ends[j]).min(hi - lo - 1);
                let _ = starts[j];
            }
        }
        Variation::Accent => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.vel = if n.start % beat == 0 { 115 } else if n.start % (beat / 2) == 0 { 90 } else { 72 };
            }
        }
    }
    t.sort_notes();
}

/// A counter-line for `bars`: on each beat where the lead sounds, a note a
/// diatonic 3rd (odd beats) or 6th (even beats) below, half-beat long; rests
/// where the lead rests. Meant for a second voice.
pub fn counter_line(song: &Song, lead: usize, bars: (u32, u32), key: &Key) -> Vec<Note> {
    let (lo, hi) = range_ticks(song, bars);
    let beat = score::PPQ as Tick;
    let Some(t) = song.tracks.get(lead) else { return vec![] };
    let mut out = Vec::new();
    let mut tick = lo;
    let mut i = 0;
    while tick < hi {
        if let Some(n) = t.notes.iter().filter(|n| n.start <= tick && n.end() > tick).max_by_key(|n| n.start) {
            let steps = if i % 2 == 0 { -2 } else { -5 };
            let p = key.step(key.snap(n.pitch), steps);
            out.push(Note::new(tick, beat / 2, p, 70));
        }
        tick += beat;
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::demo_song;

    /// 8 bars of 4/4 with sections A = 1-2 (x2) and B = 5-6 (x3).
    fn repeated() -> Song {
        let mut s = demo_song("nes");
        s.sections = vec![Section { name: "A".into(), start_bar: 1, end_bar: 2, repeat: 2, ..Default::default() }, Section { name: "B".into(), start_bar: 5, end_bar: 6, repeat: 3, ..Default::default() }];
        s
    }

    #[test]
    fn repeat_map_goes_both_ways() {
        let s = repeated();
        let bar = s.ticks_per_bar();
        let m = RepeatMap::new(&s);
        assert!(!m.is_identity());
        assert!(RepeatMap::new(&demo_song("nes")).is_identity());
        // A plays bars 1-2 twice: written bar 3 plays at bar 5
        assert_eq!(m.to_played(bar / 2), bar / 2);
        assert_eq!(m.to_played(2 * bar), 4 * bar);
        assert_eq!(m.copies(bar + 5).collect::<Vec<_>>(), vec![bar + 5, 3 * bar + 5]);
        assert_eq!(m.passes(bar), 2);
        assert_eq!(m.passes(3 * bar), 1);
        // B (written bars 5-6) plays from bar 7, three times; bar 7 after it at 13
        assert_eq!(m.copies(4 * bar).collect::<Vec<_>>(), vec![6 * bar, 8 * bar, 10 * bar]);
        assert_eq!(m.to_played(6 * bar), 12 * bar);
        for played in [0, bar + 7, 2 * bar, 3 * bar + 1, 4 * bar, 6 * bar, 9 * bar + 3, 12 * bar, 20 * bar] {
            let (src, pass) = m.to_source(played);
            assert_eq!(m.copies(src).nth(pass as usize), Some(played), "played {played}");
        }
        assert_eq!(m.to_source(3 * bar + 1), (bar + 1, 1));
        assert_eq!(m.to_source(11 * bar), (5 * bar, 2));
        assert_eq!(m.repeats().collect::<Vec<_>>(), vec![(0, 2 * bar, 2), (4 * bar, 6 * bar, 3)]);
        // a loop over A covers both passes
        assert_eq!((m.to_played(0), m.to_played(2 * bar)), (0, 4 * bar));
    }

    #[test]
    fn played_song_writes_the_repeats_out_and_lasts_longer() {
        let mut s = repeated();
        let bar = s.ticks_per_bar();
        s.set_tempo_at(bar, 200.0);
        s.set_tempo_at(7 * bar, 90.0);
        s.set_automation(0, "volume", vec![(0, 50.0), (bar, 100.0)]);
        let p = played_song(&s);
        // 8 written bars: A twice (+2), B three times (+4)
        assert_eq!(s.length_bars(), 8);
        assert_eq!(p.length_bars(), 14);
        let n = |song: &Song| song.tracks.iter().map(|t| t.notes.len()).sum::<usize>();
        let in_bars = |lo: u32, hi: u32| s.tracks.iter().flat_map(|t| &t.notes).filter(|x| x.start >= s.tick_of_bar(lo) && x.start < s.tick_of_bar(hi + 1)).count();
        assert_eq!(n(&p), n(&s) + in_bars(1, 2) + 2 * in_bars(5, 6));
        let tempos: Vec<(Tick, f64)> = p.tempos.iter().map(|t| (t.tick, t.bpm)).collect();
        assert_eq!(tempos, vec![(0, 150.0), (bar, 200.0), (2 * bar, 150.0), (3 * bar, 200.0), (13 * bar, 90.0)]);
        assert_eq!(p.automation_points(0, "volume"), &[(0, 50.0), (bar, 100.0), (2 * bar, 50.0), (3 * bar, 100.0)]);
        assert!(p.sections.iter().all(|x| x.repeat == 1));
        assert_eq!((p.sections[0].start_bar, p.sections[0].end_bar), (1, 4));
        assert_eq!((p.sections[1].start_bar, p.sections[1].end_bar), (7, 12));
        assert!(p.duration_seconds() > s.duration_seconds());
        // the playable plays the long version
        let pl = crate::Playable::new(std::sync::Arc::new(s.clone()));
        assert_eq!(pl.end_tick, p.end_tick());
        assert!(pl.end_tick > s.end_tick());
    }

    #[test]
    fn insert_delete_duplicate() {
        let mut s = demo_song("gm");
        let before: usize = s.tracks.iter().map(|t| t.notes.len()).sum();
        insert_bars(&mut s, 5, 2);
        assert_eq!(s.length_bars(), 10);
        assert_eq!(s.sections[1].start_bar, 7);
        assert_eq!(s.sections[0].end_bar, 4);
        delete_bars(&mut s, (5, 6));
        assert_eq!(s.length_bars(), 8);
        assert_eq!(s.sections[1].start_bar, 5);
        assert_eq!(s.tracks.iter().map(|t| t.notes.len()).sum::<usize>(), before);
        duplicate_bars(&mut s, (1, 4), 9);
        assert_eq!(s.length_bars(), 12);
        let t0 = &s.tracks[0];
        let a: Vec<(Tick, u8)> = t0.notes.iter().filter(|n| n.start < s.tick_of_bar(5)).map(|n| (n.start, n.pitch)).collect();
        let b: Vec<(Tick, u8)> = t0.notes.iter().filter(|n| n.start >= s.tick_of_bar(9)).map(|n| (n.start - s.tick_of_bar(9), n.pitch)).collect();
        assert_eq!(a, b);
    }

    #[test]
    fn unroll_and_reorder() {
        let mut s = demo_song("gm");
        s.sections[0].repeat = 2;
        unroll_repeats(&mut s);
        assert_eq!(s.length_bars(), 12);
        assert_eq!(s.sections[0].end_bar, 8);
        assert_eq!(s.sections[1].start_bar, 9);
        let mut s = demo_song("gm");
        let b_first: Vec<u8> = s.tracks[0].notes.iter().filter(|n| n.start >= s.tick_of_bar(5)).map(|n| n.pitch).collect();
        reorder_sections(&mut s, &[1, 0]);
        assert_eq!(s.sections[0].name, "B");
        assert_eq!(s.sections[0].start_bar, 1);
        assert_eq!(s.sections[1].start_bar, 5);
        let now_first: Vec<u8> = s.tracks[0].notes.iter().filter(|n| n.start < s.tick_of_bar(5)).map(|n| n.pitch).collect();
        assert_eq!(b_first, now_first);
    }

    #[test]
    fn variations() {
        let key = Key::parse("A minor").unwrap();
        let mut s = demo_song("gm");
        let orig = s.tracks[0].notes.clone();
        vary(&mut s, 0, (1, 2), Variation::Octave(1), Some(&key));
        assert_eq!(s.tracks[0].notes[0].pitch, orig[0].pitch + 12);
        vary(&mut s, 0, (1, 2), Variation::Octave(-1), Some(&key));
        vary(&mut s, 0, (1, 8), Variation::Diatonic(2), Some(&key));
        assert!(s.tracks[0].notes.iter().all(|n| key.in_scale(n.pitch)));
        let n = s.tracks[0].notes.len();
        vary(&mut s, 0, (1, 8), Variation::Thin, None);
        assert!(s.tracks[0].notes.len() < n);
        let mut s = demo_song("gm");
        vary(&mut s, 0, (1, 1), Variation::Retrograde, None);
        assert_eq!(s.tracks[0].notes.iter().filter(|n| n.start < s.tick_of_bar(2)).count(), 8);
        let s = demo_song("gm");
        let cl = counter_line(&s, 0, (1, 2), &key);
        assert_eq!(cl.len(), 8);
        assert!(cl.iter().all(|n| key.in_scale(n.pitch)));
    }
}
