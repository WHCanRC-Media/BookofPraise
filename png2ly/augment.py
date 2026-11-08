#!/usr/bin/env python3
"""Ingest songs from the Authorized Augment PDF into lilypond/ song folders.

The Augment is born-digital: its notation is set in Bravura (a SMuFL font) and
its text sits in a real text layer. That gives us two things the old scan
pipeline had to guess at:

- the key signature, read exactly from the Bravura accidental glyphs that sit
  between the clef and the first notehead of each staff system, because
  Audiveris does not reliably report `fifths` on these renders;
- the lyrics, taken from the text layer instead of OCR. The verse printed under
  the staff is already syllabified in the book ("right eous ness"), which gives
  a syllable-per-note reading we can check against the OMR note count.

Music still goes through Audiveris, as in png2ly/run_all.py: pages are rendered
to PNG at high DPI and handed to the existing detect/crop/OMR chain.

The text needs both of the Augment's own files, because each is lossy on its
own. The PDF carries the syllable division, since the verse under the staff is
printed already split, but its text layer drops words: those set in small caps
(the underlaid verse of Psalm 4A comes out "for you a lone, O gra cious", with
LORD missing), those set with letter spacing (which arrive one word per
letter), and those containing an `fl` or `Th` ligature (drawn as outlines, so
absent from the text layer altogether). The RTF has every word, the right
capitalisation, and -- as literal `\x0b` vertical tabs, not newlines -- the
line breaks. So words and line structure come from the RTF, syllable division
from the PDF, reconciled per verse by `syllabify_underlaid`.

What the OMR gets wrong, and what catches it
--------------------------------------------
The Bravura noteheads can be counted exactly, so `notehead_census` is the
arbiter whenever it and Audiveris disagree. Across the 53 Augment songs the
OMR dropped notes on five of them, always **below a ledger line**; invented a
rest on one; misread a sixteenth as a quarter on two; returned **nothing at
all** on two; and on Hymn A31 read every note in the clefless continuation
systems exactly one diatonic step too high. That last one is the dangerous
case: the note count, the census and the dot count all still agree, because
only the pitches are wrong. Audiveris is also no use on a two-staff SATB
layout (Hymn A22) -- it interleaves the voices and there is no way to isolate
the melody.

So treat `notes.ly` as a draft. Pitches can be derived exactly from the trace
instead: the staff rules are `stroke_path`s, one diatonic step is ~2.2415pt,
and the clef glyph fixes the reference -- except on page 87 system 5, where
the clef is engraved 3.1pt above where the staff actually is.

Two other things about this particular book
-------------------------------------------
Pages 48, 49 and 50 are **not** Bravura: they are the older Petrucci
engraving, so the census, key detection, dot count and beam hints all return
nothing for Hymn 1 and Hymn 55. Those pages also carry the Augment's only
amendment to an existing plate -- a white fill plus an overlay-font text run,
which makes its corrections self-identifying in the content stream.

An undertie (two syllables on one note) is engraved as a MinionPro closing
parenthesis turned on its side, not as a combining mark. 44 of the 45 in the
book sit in the running-text verses rather than under a staff, because under
the staff the hyphen and the note positions already say which syllable takes
which note. `underties` finds them and `word_boxes` drops them, so they no
longer read as words of the verse.

What the written files have to satisfy
--------------------------------------
Two checks run over a finished song, and they are not the same check.
`render_ly.py --check` compares note and syllable counts. The application
runs a second one at render time, `lyric_check.rs`, which compares the text
actually drawn on the slide against `lyrics/<song>.txt` **line by line**.

So `lyrics/<song>.txt` must have exactly one line per line of music, matching
the verse's `lyricmode` line for line. Where a tune breaks a sentence across
two systems, the plain text has to break in the same place -- Hymn A16 prints
six lines of text under seven systems, and its text file needs seven. A
verse that satisfies the count check can still fail this one, and the result
is a warning in the app rather than anything the tooling here reports.

The normalisation is lenient: it lowercases and keeps only alphanumerics, so
punctuation, quote style, `_` and combining marks such as U+035C cannot cause
a mismatch. Only the words and the line divisions matter.
"""

import argparse
import collections
import difflib
import functools
import os
import re
import shutil
import subprocess
import sys
import tempfile

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
REPO_DIR = os.path.dirname(SCRIPT_DIR)

sys.path.insert(0, SCRIPT_DIR)
from png2ly import (
    detect_staff_systems,
    crop_lines,
    run_audiveris,
    extract_mxl,
    parse_musicxml,
    apply_key_signature,
    build_notes_ly,
)

RENDER_DPI = 600

# SMuFL codepoints we care about, as mutool names them in a trace.
GLYPH_CLEF = {"uniE050": "gClef", "uniE05C": "cClef", "uniE062": "fClef"}
GLYPH_NOTEHEAD = {"uniE0A2", "uniE0A3", "uniE0A4"}
GLYPH_BLACK = "uniE0A4"   # quarter and shorter; the only notehead a beam joins
GLYPH_FLAT = "uniE260"
GLYPH_NATURAL = "uniE261"
GLYPH_SHARP = "uniE262"
GLYPH_AUG_DOT = "uniE1E7"


# ── PDF reading ─────────────────────────────────────────────────────


def page_text(pdf, page):
    """Return the text layer of one page, with the printed layout preserved."""
    out = subprocess.run(
        ["pdftotext", "-layout", "-f", str(page), "-l", str(page), pdf, "-"],
        capture_output=True, text=True,
    )
    return out.stdout


def page_trace(pdf, page):
    """Return mutool's drawing trace for one page as XML text."""
    return subprocess.run(
        ["mutool", "draw", "-F", "trace", "-o", "-", pdf, str(page)],
        capture_output=True, text=True,
    ).stdout


def _translate(transform):
    """The `e, f` of a `1 0 0 -1 e f` trace transform.

    Glyph coordinates in the trace are text-space: the page places them at
    `x + e` across and `f - y` down from the top. Both translates matter --
    applying only `f` leaves x in text space while y is in device space, which
    puts every glyph 24pt out against anything measured off the page, such as
    the word boxes or the augmentation dots. `f` is not the page height either:
    this PDF trims with an offset and uses 672 for a 648pt page.
    """
    parts = transform.split()
    if len(parts) != 6:
        return 0.0, 0.0
    return float(parts[4]), float(parts[5])


def bravura_glyphs(pdf, page):
    """Return [(glyph_name, x, y)] for every Bravura glyph drawn on a page.

    Coordinates are in points measured down from the top of the page, so they
    compare directly with the word boxes `pdftotext -bbox` reports.
    """
    glyphs = []
    for block in re.finditer(r"<fill_text\b([^>]*)>(.*?)</fill_text>",
                             page_trace(pdf, page), re.S):
        tm = re.search(r'transform="([^"]*)"', block.group(1))
        shift, flip = _translate(tm.group(1)) if tm else (0.0, 0.0)
        for span in re.finditer(
            r'<span font="[^"]*Bravura"[^>]*>(.*?)</span>', block.group(2), re.S
        ):
            for g in re.finditer(
                r'glyph="(uni[0-9A-F]+)" x="([-\d.]+)" y="([-\d.]+)"', span.group(1)
            ):
                glyphs.append((
                    g.group(1),
                    float(g.group(2)) + shift,
                    flip - float(g.group(3)),
                ))
    return glyphs


def group_systems(glyphs, gap=20.0):
    """Cluster glyphs into staff systems by vertical position.

    Returns a list of systems, topmost first, each a list of (glyph, x, y).
    """
    if not glyphs:
        return []
    ordered = sorted(glyphs, key=lambda g: g[2])
    systems = [[ordered[0]]]
    for g in ordered[1:]:
        if abs(g[2] - systems[-1][-1][2]) > gap:
            systems.append([])
        systems[-1].append(g)
    return systems


def key_fifths_from_pdf(pdf, pages, bands=None):
    """Read the key signature from the Bravura key-signature accidentals.

    The accidentals of a key signature are the ones left of the first notehead
    in a system. Their count gives the number of flats or sharps; the sign
    gives the direction. Systems are expected to agree, and the majority wins.
    """
    votes = []
    for page in pages:
        band = (bands or {}).get(page)
        glyphs = [g for g in bravura_glyphs(pdf, page) if band_contains(band, g[2])]
        for system in group_systems(glyphs):
            heads = [g for g in system if g[0] in GLYPH_NOTEHEAD]
            if not heads:
                continue
            first_head_x = min(g[1] for g in heads)
            flats = {round(g[1], 1) for g in system
                     if g[0] == GLYPH_FLAT and g[1] < first_head_x}
            sharps = {round(g[1], 1) for g in system
                      if g[0] == GLYPH_SHARP and g[1] < first_head_x}
            if flats and not sharps:
                votes.append(-len(flats))
            elif sharps and not flats:
                votes.append(len(sharps))
            else:
                votes.append(0)
    if not votes:
        return 0, votes
    return max(set(votes), key=votes.count), votes


def notehead_census(pdf, pages, bands=None):
    """Count noteheads and augmentation dots, as an independent check on OMR."""
    counts = {}
    for page in pages:
        band = (bands or {}).get(page)
        for name, _x, y in bravura_glyphs(pdf, page):
            if not band_contains(band, y):
                continue
            if name in GLYPH_NOTEHEAD or name == GLYPH_AUG_DOT:
                counts[name] = counts.get(name, 0) + 1
    return counts


def census_notes(census):
    """Total noteheads in a census, ignoring the augmentation dots."""
    return sum(v for k, v in census.items() if k in GLYPH_NOTEHEAD)


# ── Lyrics from the text layer ──────────────────────────────────────

VERSE_START = re.compile(r"^\s*(\d+)\.\s+(\S.*)$")
# The Bravura notation reaches the text layer as private-use codepoints, so a
# staff line shows up as a line of U+E0A4 noteheads and U+E260 flats.
NOTATION_CHARS = re.compile("^[\\s\\ue000-\\uf8ff]*$")
# Lines that end a verse rather than continue it: attributions, credits and
# the printed page number.
# The bare word the book prints after a later verse to say "now sing the
# refrain". It is a cue, not a line of the verse, and the vertical tabs leave
# it glued to the verse's last line rather than on its own.
REFRAIN_CUE = re.compile(r"\s*\bRefrain\s*$")
# A credit that is only a name carries no date and no abbreviation, so CREDIT
# cannot see it. It runs on from the final verse's last sentence: "...dealt
# with me. Christopher Idle". Only ever reported, never stripped -- a verse
# really can end on a capitalised word.
TRAILING_CREDIT = re.compile(
    r"[.!?\u201d]\s+([A-Z][A-Za-z.'\u2019-]*(?:\s+[A-Za-z.'\u2019-]+){0,6})$"
)
TERMINATOR = re.compile(
    r"^\s*(\d+\s*$|©|\(c\)|OPC/|URCNA|Text:|Tune:|Music:|alt\.\s*$)", re.I
)
# A credit line can also look nothing like the above -- "Psalter, 1912",
# "St. 1-4: Psalter, 1912; alt.", "Latin hymn, ca. 8th cent." -- and then it
# gets glued onto the last verse. What every one of them has and no line of
# verse does is a date or an editorial abbreviation, so match on those.
# Checked against the whole Augment: this stops 36 credit lines and leaves
# all 1338 real verse lines alone.
CREDIT = re.compile(
    r"©|\(c\)\s"
    r"|\b1[2-9]\d\d\b|\b20[0-2]\d\b"
    r"|\bca\.\s*\d|\b\d+(?:st|nd|rd|th)\s+cent\."
    r"|\b(?:attr|vers|tr|arr|adapt|anon)\."
    r"|^\s*(?:st\.|sts\.|latin\b|greek\b|hebrew\b)"
    r"|used by permission|all rights reserved|public domain|\badmin\."
    r"|\b(?:text|words)\s+and\s+(?:tune|music)\b",
    re.I,
)
RUNNING_HEAD = re.compile(r"^\s*(PSALM|HYMN)\s+A?\d+[A-Z]?\s*$")


def page_lines_for_song(pdf, page, heading=None, next_heading=None):
    """The text-layer lines of a page that belong to one song.

    `pdftotext` emits a page in reading order, so a page shared by two songs
    is cut at the next song's heading, and at this song's own heading when it
    is the one starting partway down.
    """
    lines = page_text(pdf, page).splitlines()
    if next_heading:
        for i, line in enumerate(lines):
            if re.match(rf"^\s*{re.escape(next_heading)}\b", line):
                lines = lines[:i]
                break
    if heading:
        for i, line in enumerate(lines):
            # Skip the running head at the very top; the title proper is the
            # one that follows other content.
            if i > 2 and re.match(rf"^\s*{re.escape(heading)}\b", line):
                lines = lines[i:]
                break
    return lines


def word_rows(pdf, page, tolerance=2.0):
    """Group a page's words into printed rows: [(y, [word, ...])], top first.

    `pdftotext -layout` is no use for the underlaid verse: it breaks one
    printed line into several ragged rows when the syllables are nudged around
    to sit over their notes, so Psalm 13A's first line arrives as "How" and
    then "long will you for get me,". Word boxes carry the real y, so grouping
    by that reconstructs the line as printed.
    """
    rows = []
    for y, x, text in sorted(word_boxes(pdf, page)):
        if not text.strip():
            continue
        if rows and abs(y - rows[-1][0]) <= tolerance:
            rows[-1][1].append((x, text))
        else:
            rows.append((y, [(x, text)]))
    # Within a row the words are laid out left to right, not in reading order.
    return [(y, [t for _x, t in sorted(words)]) for y, words in rows]


def underlay_lines(pdf, page, band=None):
    """The lyric line printed under each staff system on a page.

    Returns [(verse_number_or_None, line)], top to bottom. Taking the first
    word row below each staff sidesteps both of `-layout`'s problems: ragged
    row splitting, and the leading notation glyph that hides the "1." marker.
    """
    glyphs = [g for g in bravura_glyphs(pdf, page) if band_contains(band, g[2])]
    systems = group_systems(glyphs)
    rows = [r for r in word_rows(pdf, page) if band_contains(band, r[0])]
    lines = []
    for system in systems:
        bottom = max(g[2] for g in system)
        below = [r for r in rows if r[0] > bottom]
        if not below:
            continue
        _y, words = below[0]
        number = None
        # The verse marker ("1.") sits at the head of the verse's first line.
        if words and re.fullmatch(r"\d+\.", words[0]):
            number = int(words[0][:-1])
            words = words[1:]
        lines.append((number, " ".join(words)))
    return lines


def underlay_verses(pdf, pages, bands=None):
    """Return {verse_number: [line, ...]} for the verses set under the staff.

    A song whose last verse is also underlaid prints its tune twice, so each
    run of staff systems that starts with a verse marker is one verse.
    """
    verses = {}
    current = None
    for page in pages:
        for number, line in underlay_lines(pdf, page, (bands or {}).get(page)):
            if number is not None:
                current = number
                verses[current] = []
            if current is not None:
                verses[current].append(line)
    return verses


def extract_verses(pdf, pages, heading=None, next_heading=None):
    """Return {verse_number: [line, ...]} from the text layer of the pages.

    The verse printed under the staff keeps the book's syllable spacing; the
    remaining verses come out as ordinary lines.
    """
    verses = {}
    current = None
    for page in pages:
        for raw in page_lines_for_song(pdf, page, heading, next_heading):
            line = raw.rstrip()
            if not line.strip() or NOTATION_CHARS.match(line):
                continue
            # A line of the text layer with no letters or digits in it is not
            # a line of verse. These are the stray marks the engraving leaves
            # behind -- most often the sideways parenthesis of an undertie,
            # which `word_boxes` can drop by position but `pdftotext -layout`
            # gives no coordinates for. Left in, each one adds a phantom line
            # to its verse.
            if not any(c.isalnum() for c in line):
                continue
            if RUNNING_HEAD.match(line):
                current = None
                continue
            m = VERSE_START.match(line)
            if m:
                current = int(m.group(1))
                verses[current] = [m.group(2).strip()]
                continue
            if TERMINATOR.match(line) or CREDIT.search(line):
                current = None
                continue
            if current is not None:
                verses[current].append(line.strip())
    return verses


def all_verses(pdf, pages, bands=None, heading=None, next_heading=None):
    """Every verse of a song, the underlaid ones keeping their syllables.

    `extract_verses` reads `pdftotext -layout`, which cannot see the underlaid
    verse's number: the book prints "1." on the staff's own baseline, so the
    marker and its words land on different output rows and the verse is missed
    altogether -- exactly the verse whose syllable division is the point of
    reading the PDF. `underlay_verses` recovers it from the word boxes, so
    prefer it wherever it found something.
    """
    verses = dict(extract_verses(pdf, pages, heading, next_heading))
    for num, lines in underlay_verses(pdf, pages, bands).items():
        if lines:
            verses[num] = lines
    return verses


def syllables(line):
    """Split a syllabified lyric line into its syllables.

    The book separates syllables within a word by a space, so a plain split is
    right for the underlaid verse and wrong for the rest -- which is exactly
    what the note-count check is there to catch.
    """
    return [s for s in line.split() if s]


#  The RTF ends each printed line of a verse with a vertical tab rather than a
#  paragraph break. Converters drop it silently, which makes a verse look like
#  one run-on line, so it is marked before conversion and split on afterwards.
RTF_LINE_BREAK = b"\x0b"
LINE_MARK = "@@BR@@"


def rtf_verses(rtf, song_heading, next_heading):
    """Return {verse_number: [line, ...]} for one song from the Augment RTF.

    This is the authority on a verse's text: it has every word, the right
    capitalisation, and -- once the vertical tabs are preserved -- the line
    breaks as printed. What it does not carry is syllable division, which only
    the underlaid verse in the PDF shows.
    """
    raw = open(rtf, "rb").read().replace(RTF_LINE_BREAK, f" {LINE_MARK} ".encode())
    with tempfile.NamedTemporaryFile(suffix=".rtf", delete=False) as tmp:
        tmp.write(raw)
        marked = tmp.name
    try:
        plain = subprocess.run(
            ["pandoc", "-f", "rtf", "-t", "plain", marked],
            capture_output=True, text=True, check=True,
        ).stdout
    finally:
        os.unlink(marked)

    start = plain.find(song_heading)
    if start < 0:
        raise ValueError(f"{song_heading} not found in {rtf}")
    end = plain.find(next_heading, start + len(song_heading))
    block = plain[start + len(song_heading):end if end > 0 else len(plain)]

    verses = {}
    current = None
    for raw_line in block.split("\n"):
        line = raw_line.strip()
        m = VERSE_START.match(raw_line)
        if m:
            current = int(m.group(1))
            verses[current] = m.group(2).strip()
        elif (current is not None and line and not TERMINATOR.match(line)
              and not CREDIT.search(line)):
            # pandoc hard-wraps long verses; rejoin its continuation lines and
            # let the preserved marks say where the real breaks are.
            verses[current] += " " + line
        elif current is not None:
            current = None
    out = {}
    for num, text in verses.items():
        lines = [" ".join(part.split()) for part in text.split(LINE_MARK)
                 if part.strip()]
        if lines:
            lines[-1] = REFRAIN_CUE.sub("", lines[-1])
            if not lines[-1]:
                lines.pop()
        out[num] = lines
    return out


def _letters(text):
    """Collapse text to its comparable characters: no spaces, lowercased."""
    return "".join(c.lower() for c in text if not c.isspace())


def syllabify_underlaid(pdf_lines, rtf_text):
    """Reconcile the book's syllable spacing with the RTF's complete words.

    `pdf_lines` is the underlaid verse as the PDF text layer gives it, one entry
    per staff line, syllables separated by spaces but word boundaries lost.
    `rtf_text` is the same verse from the RTF: every word, no line breaks.

    Concatenating both sides removes the ambiguity -- "my com fort in dis tress."
    and "my comfort in distress." reduce to the same letters -- so aligning the
    two strings recovers which spaces were word breaks and which were syllable
    breaks, and reveals any word the PDF dropped.

    Returns (lines, warnings), where each line is a list of words and each word
    is a list of its syllables.
    """
    # Walk the PDF side, remembering which line and syllable each letter is in.
    if isinstance(rtf_text, (list, tuple)):
        rtf_text = " ".join(rtf_text)
    pdf_owner = []
    for li, line in enumerate(pdf_lines):
        for si, syl in enumerate(syllables(line)):
            pdf_owner.extend((li, si) for _ in _letters(syl))
    pdf_concat = _letters(" ".join(pdf_lines))

    # Walk the RTF side, remembering which word each letter is in.
    rtf_words = rtf_text.split()
    rtf_owner = []
    for wi, word in enumerate(rtf_words):
        rtf_owner.extend(wi for _ in _letters(word))
    rtf_concat = _letters(rtf_text)

    # Map every RTF letter to a (line, syllable) slot via the alignment, so a
    # letter the PDF never showed inherits the slot of the letter before it.
    slot_of = [None] * len(rtf_concat)
    matcher = difflib.SequenceMatcher(None, rtf_concat, pdf_concat, autojunk=False)
    for i, j, n in matcher.get_matching_blocks():
        for k in range(n):
            slot_of[i + k] = pdf_owner[j + k]
    warnings = []
    unmatched = [i for i, s in enumerate(slot_of) if s is None]
    last = None
    for i, slot in enumerate(slot_of):
        if slot is None:
            slot_of[i] = last
        else:
            last = slot
    if slot_of and slot_of[0] is None:
        slot_of = [(0, 0) if s is None else s for s in slot_of]
    if unmatched:
        missing = sorted({rtf_words[rtf_owner[i]] for i in unmatched})
        warnings.append(
            "words in the RTF but not in the PDF text layer "
            f"(small caps are dropped there): {', '.join(missing)}"
        )

    # Rebuild: group RTF letters by word, and split each word wherever the
    # syllable slot changes.
    lines = [[] for _ in pdf_lines]
    for wi, word in enumerate(rtf_words):
        idxs = [i for i, w in enumerate(rtf_owner) if w == wi]
        if not idxs:
            continue
        line_idx = slot_of[idxs[0]][0]
        pieces, current_slot, buf = [], slot_of[idxs[0]], ""
        letter_pos = 0
        for ch in word:
            if ch.isspace():
                continue
            slot = slot_of[idxs[letter_pos]]
            if slot != current_slot and buf:
                pieces.append(buf)
                buf = ""
                current_slot = slot
            buf += ch
            letter_pos += 1
        if buf:
            pieces.append(buf)
        # Restore the original characters (punctuation and case) per piece.
        pieces = _merge_vowelless(_restore_case(word, pieces))
        lines[line_idx].append(pieces)
    return lines, warnings


VOWELS = re.compile(r"[aeiouyAEIOUY]")


def _merge_vowelless(pieces):
    """Join any piece that has no vowel onto its neighbour.

    The underlaid verse spreads a word's letters out to sit over their notes,
    and `pdftotext` reports widely spaced letters as separate words: "his"
    arrives as `h`, `i`, `s` and would otherwise be written `h -- i -- s`,
    three syllables where the music has one. No English syllable lacks a
    vowel, so a vowelless piece is always a fragment of its neighbour.
    """
    if len(pieces) < 2:
        return pieces
    out = []
    for piece in pieces:
        if out and not VOWELS.search(piece):
            out[-1] += piece
        else:
            out.append(piece)
    # A leading consonant cluster ("s" of "s-ing") has nothing before it to
    # join, so it absorbs what follows instead.
    while len(out) > 1 and not VOWELS.search(out[0]):
        out[0] += out.pop(1)
    return out


def _restore_case(word, pieces):
    """Re-cut the original `word` at the lengths of its lowercased `pieces`."""
    out, pos = [], 0
    for piece in pieces:
        take = 0
        count = 0
        while pos + take < len(word) and count < len(piece):
            if not word[pos + take].isspace():
                count += 1
            take += 1
        out.append(word[pos:pos + take])
        pos += take
    if pos < len(word):
        out[-1] += word[pos:]
    return out


def format_lyricmode(lines):
    """Render syllabified lines into the repo's lyricmode convention."""
    out = []
    for words in lines:
        rendered = []
        for pieces in words:
            rendered.append(" -- ".join(pieces))
        out.append(" ".join(rendered))
    return out


# ── OMR ─────────────────────────────────────────────────────────────


def render_pages(pdf, pages, out_dir):
    """Render pages to grayscale PNGs at RENDER_DPI. Returns the paths."""
    os.makedirs(out_dir, exist_ok=True)
    paths = []
    for page in pages:
        prefix = os.path.join(out_dir, f"page{page}")
        subprocess.run(
            ["pdftocairo", "-png", "-r", str(RENDER_DPI), "-gray",
             "-f", str(page), "-l", str(page), pdf, prefix],
            capture_output=True, text=True, check=True,
        )
        produced = [f for f in os.listdir(out_dir)
                    if f.startswith(f"page{page}-") and f.endswith(".png")]
        paths.extend(os.path.join(out_dir, f) for f in sorted(produced))
    return paths


def count_printed_dots(pdf, pages, bands=None):
    """Count the augmentation dots printed on the given pages.

    Unlike noteheads and accidentals, a dot is not a Bravura glyph here: it is
    drawn as a filled circle, four curveto segments wide. So the glyph census
    cannot see dots, and only this path count can confirm the OMR's dotted
    notes. A dot sits at its transform's origin rather than in its own
    coordinates, so that is what places it on the page.
    """
    total = 0
    for page in pages:
        band = (bands or {}).get(page)
        for path in re.finditer(r"<fill_path\b([^>]*)>(.*?)</fill_path>",
                                page_trace(pdf, page), re.S):
            attrs, body = path.group(1), path.group(2)
            if body.count("<curveto") != 4 or "<lineto" in body:
                continue
            xs = [float(v) for v in re.findall(r'x\d?="([-\d.]+)"', body)]
            ys = [float(v) for v in re.findall(r'y\d?="([-\d.]+)"', body)]
            if not (xs and ys) or max(xs) - min(xs) >= 3 or max(ys) - min(ys) >= 3:
                continue
            tm = re.search(r'transform="([^"]*)"', attrs)
            parts = tm.group(1).split() if tm else []
            y_top = float(parts[5]) if len(parts) == 6 else 0.0
            if band is None or band[0] <= y_top < band[1]:
                total += 1
    return total


def beamed_pairs(pdf, pages, bands=None, max_gap=16.0):
    """Find noteheads close enough together to be beamed, per staff system.

    A beam groups notes sung on one syllable, so these are where a line's
    syllables will fall short of its notes. Returns [(system_index, note_index)]
    naming the first note of each close pair, counting notes from 0 within the
    system. This is a hint for a human to confirm against the page, not a
    decision -- an explicit slur does the same job without a beam.
    """
    hints = []
    index = 0
    for page in pages:
        band = (bands or {}).get(page)
        glyphs = [g for g in bravura_glyphs(pdf, page) if band_contains(band, g[2])]
        for system in group_systems(glyphs):
            heads = sorted((g for g in system if g[0] in GLYPH_NOTEHEAD),
                           key=lambda g: g[1])
            for i in range(len(heads) - 1):
                # Only black noteheads carry beams; a half or whole cannot be
                # beamed, so such a pair is never a beamed melisma however
                # close together it is printed.
                if heads[i][0] != GLYPH_BLACK or heads[i + 1][0] != GLYPH_BLACK:
                    continue
                if heads[i + 1][1] - heads[i][1] < max_gap:
                    hints.append((index, i))
            index += 1
    return hints


# An undertie is engraved as a MinionPro closing parenthesis turned on its
# side, not as a combining mark, so it reaches the text layer as a stray ")"
# and gets read as a word -- which is what turns a verse into one with extra
# one-token "lines".
UNDERTIE_TRM = 'trm="0 -11 11 0"'
UNDERTIE_X_SHIFT = 28.0
PAGE_TRACE_HEIGHT_PT = 672.0
UNDERTIE_GLYPH = re.compile(r'<g unicode="\)" glyph="parenright" x="([\d.]+)" y="([\d.]+)"')


@functools.lru_cache(maxsize=None)
def underties(pdf, page):
    """[(x, y)] of every undertie on a page, in the word boxes' own space.

    The glyph is drawn rotated, so its trace coordinates need converting
    before they can be compared with anything from `pdftotext -bbox`:
    measured across pages 69, 70 and 83, x is 28.0 to the left and y is
    `672 - y`, the same page constant `_translate` documents.
    """
    out = []
    for block in page_trace(pdf, page).split("<span")[1:]:
        if UNDERTIE_TRM not in block:
            continue
        for m in UNDERTIE_GLYPH.finditer(block):
            x, y = float(m.group(1)), float(m.group(2))
            out.append((x - UNDERTIE_X_SHIFT, PAGE_TRACE_HEIGHT_PT - y))
    return tuple(out)


def count_omr_dots(all_lines):
    """Count the dotted notes the OMR reported."""
    return sum(1 for ln in all_lines for n in ln if n.get("dot"))


WORD_BOX = re.compile(
    r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">([^<]*)</word>'
)
# A heading this near the top of the page is the running head of a song
# carried over from the previous page, not the start of a new one.
RUNNING_HEAD_TOP_PT = 60.0
PAGE_HEIGHT_PT = 648.0


def word_boxes(pdf, page):
    """Return [(y_top_pt, x_left_pt, text)] for every real word on a page.

    y is measured downwards. Notation drawn from the Bravura font reaches the
    text layer as private-use codepoints and is dropped here, so only words
    remain.
    """
    out = subprocess.run(
        ["pdftotext", "-bbox", "-f", str(page), "-l", str(page), pdf, "-"],
        capture_output=True, text=True,
    )
    ties = underties(pdf, page)
    boxes = []
    for m in WORD_BOX.finditer(out.stdout):
        text = m.group(5)
        if NOTATION_CHARS.match(text):
            continue
        x, y = float(m.group(1)), float(m.group(2))
        # Drop the sideways parenthesis an undertie is drawn with, so it is not
        # read as a word of the verse. Match it by position rather than by the
        # text alone: a genuine ")" appears elsewhere in the book.
        if text == ")" and any(abs(x - tx) < 2.0 for tx, _ty in ties):
            continue
        boxes.append((y, x, text))
    return boxes


def heading_positions(boxes, heading):
    """Find where a heading like 'PSALM 23A' starts, as y positions in points."""
    kind, number = heading.split()
    ys = []
    for i, (y, _x, text) in enumerate(boxes):
        if text != kind:
            continue
        for y2, _x2, text2 in boxes[i + 1:i + 3]:
            if text2 == number and abs(y2 - y) < 1.0:
                ys.append(y)
                break
    return sorted(ys)


def song_band(pdf, page, heading, next_heading):
    """The vertical slice of a page that belongs to one song, in points.

    Several songs share a page in the Augment -- Psalm 23A starts halfway down
    the page that finishes Psalm 22A -- so a page has to be cut at the next
    song's title before any of it is read, whether by the OMR or the glyph
    census. y is measured downwards from the top of the page.
    """
    boxes = word_boxes(pdf, page)
    starts = [y for y in heading_positions(boxes, heading) if y >= RUNNING_HEAD_TOP_PT]
    top = starts[0] if starts else 0.0
    ends = [y for y in heading_positions(boxes, next_heading)
            if y >= RUNNING_HEAD_TOP_PT and y > top]
    bottom = ends[0] if ends else PAGE_HEIGHT_PT
    return top, bottom


def song_bands(pdf, pages, heading, next_heading):
    """Band every page of a song: {page: (top_pt, bottom_pt)}."""
    return {p: song_band(pdf, p, heading, next_heading) for p in pages}


def band_contains(band, y):
    """Is a point inside the band? Both are measured down from the page top."""
    if band is None:
        return True
    top, bottom = band
    return top <= y < bottom


def _line_signature(notes):
    """A comparable shape for one staff line, ignoring nothing that matters."""
    return tuple(
        ("r", n["type"]) if n["is_rest"]
        else (n["step"], n["octave"], n["alter"], n["type"], n.get("dot", False))
        for n in notes
    )


def near_repeat_period(all_lines, threshold=0.85):
    """The smallest period at which the lines nearly repeat, or None.

    `dedupe_repeated_tune` demands exact equality, and a single OMR misread
    breaks it: Psalm 84A prints its tune twice and the OMR read it twice, but
    one dropped eighth in the second statement left all 16 lines in place and
    the song came out doubled. A near match is never safe to act on by itself
    -- a hymn in AABA form really does repeat its opening lines -- so this
    only reports a suspicion for someone to check against the page.
    """
    sigs = [_line_signature(ln) for ln in all_lines]
    n = len(sigs)
    for period in range(1, n // 2 + 1):
        if n % period:
            continue
        ratios = [
            difflib.SequenceMatcher(None, sigs[i], sigs[i % period]).ratio()
            for i in range(period, n)
        ]
        if ratios and min(ratios) >= threshold:
            return period, min(ratios)
    return None


def dedupe_repeated_tune(all_lines):
    """Drop repeated statements of the same tune.

    A song whose last verse is also set under the staff prints its tune twice,
    so the OMR yields the melody once per printed statement. Keep one.
    """
    sigs = [_line_signature(ln) for ln in all_lines]
    n = len(sigs)
    for period in range(1, n // 2 + 1):
        if n % period:
            continue
        if all(sigs[i] == sigs[i % period] for i in range(n)):
            return all_lines[:period], n // period
    return all_lines, 1


def omr_page(png_path, tmpdir, band=None):
    """Run the existing detect/crop/Audiveris chain over one rendered page.

    `band` is an optional (top, bottom) pixel range; staves outside it belong
    to a different song printed on the same page and are skipped.
    """
    try:
        systems, img_height = detect_staff_systems(png_path)
    except ValueError:
        # A continuation page carrying only verse text has no staves. That is
        # ordinary for a multi-page song, not a failure.
        return []
    if band is not None:
        top, bottom = band
        systems = [s for s in systems if top <= (s[0] + s[1]) / 2 < bottom]
    if not systems:
        return []
    line_dir = tempfile.mkdtemp(prefix="lines_", dir=tmpdir)
    line_paths = crop_lines(png_path, systems, img_height, line_dir)
    lines = []
    for line_path in line_paths:
        try:
            mxl = run_audiveris(line_path, tmpdir)
            notes, _fifths = parse_musicxml(extract_mxl(mxl, tmpdir))
        except Exception as exc:
            print(f"    WARNING: OMR failed on {os.path.basename(line_path)}: {exc}")
            notes = []
        lines.append(notes)
    return lines


# ── Main ────────────────────────────────────────────────────────────


def ingest(pdf, song_id, pages, out_dir, heading=None, next_heading=None,
           keep_renders=None):
    """Read one song out of the PDF. Returns a dict describing what was found."""
    tmpdir = tempfile.mkdtemp(prefix="augment_")
    try:
        bands = song_bands(pdf, pages, heading, next_heading) if heading else {}
        scale = RENDER_DPI / 72.0
        render_dir = keep_renders or os.path.join(tmpdir, "render")
        png_paths = render_pages(pdf, pages, render_dir)

        all_lines = []
        for page, png_path in zip(pages, png_paths):
            band = bands.get(page)
            px_band = (band[0] * scale, band[1] * scale) if band else None
            all_lines.extend(omr_page(png_path, tmpdir, px_band))
        all_lines = [ln for ln in all_lines if ln]

        fifths, votes = key_fifths_from_pdf(pdf, pages, bands)
        keyed = [apply_key_signature(ln, fifths) for ln in all_lines]
        census = notehead_census(pdf, pages, bands)
        omr_dots = count_omr_dots(keyed)
        printed_dots = count_printed_dots(pdf, pages, bands)
        beam_hints = beamed_pairs(pdf, pages, bands)
        near = near_repeat_period(keyed)
        keyed, statements = dedupe_repeated_tune(keyed)
        # Hints are numbered over every system read, including the repeats of
        # a doubled tune; fold them onto the statement that was kept.
        if statements > 1:
            beam_hints = sorted({(s % len(keyed), i) for s, i in beam_hints})

        verses = all_verses(pdf, pages, bands, heading, next_heading)
        note_counts = [len([n for n in ln if not n["is_rest"]]) for ln in keyed]

        os.makedirs(out_dir, exist_ok=True)
        notes_path = os.path.join(out_dir, "notes.ly")
        # When the OMR reads nothing at all there is no draft to offer, and
        # writing an empty melody over an existing notes.ly destroys whatever
        # was there -- which is how a hand-verified Hymn 58 was overwritten.
        # Leave the file alone and let the caller report the failure.
        if not any(keyed):
            notes_path = None
        else:
            with open(notes_path, "w") as f:
                f.write(build_notes_ly(keyed, fifths))

        return {
            "song_id": song_id,
            "pages": pages,
            "fifths": fifths,
            "key_votes": votes,
            "statements": statements,
            "note_counts": note_counts,
            "census": census,
            "omr_dots": omr_dots,
            "printed_dots": printed_dots,
            "beam_hints": beam_hints,
            "near_period": near,
            "verses": verses,
            "notes_path": notes_path,
        }
    finally:
        shutil.rmtree(tmpdir, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--pdf", required=True, help="Path to the Augment PDF")
    ap.add_argument("--rtf", help="Path to the Augment RTF (authority on words)")
    ap.add_argument("--heading", help="Song heading in the RTF, e.g. 'PSALM 4A'")
    ap.add_argument("--next-heading", help="Heading of the following song in the RTF")
    ap.add_argument("--song", required=True, help="Song id, e.g. psalm4a or hymna1")
    ap.add_argument("--pages", required=True,
                    help="PDF pages holding the song, e.g. 11-12 or 11,12")
    ap.add_argument("--out", help="Output song folder (default: lilypond/<song>)")
    ap.add_argument("--keep-renders", help="Directory to keep the page PNGs in")
    args = ap.parse_args()

    pages = []
    for part in args.pages.split(","):
        if "-" in part:
            lo, hi = part.split("-")
            pages.extend(range(int(lo), int(hi) + 1))
        else:
            pages.append(int(part))

    out_dir = args.out or os.path.join(REPO_DIR, "lilypond", args.song)
    info = ingest(args.pdf, args.song, pages, out_dir,
                  args.heading, args.next_heading, args.keep_renders)

    print(f"{info['song_id']}: pages {info['pages']}")
    print(f"  key: fifths={info['fifths']} (per-system votes: {info['key_votes']})")
    print(f"  tune printed {info['statements']}x; kept one statement")
    near = info["near_period"]
    if info["statements"] == 1 and near:
        period, ratio = near
        print(f"  *** THE TUNE MAY BE PRINTED {len(info['note_counts']) // period}x. ***")
        print(f"      Lines {period + 1}+ repeat lines 1-{period} to within"
              f" {ratio:.0%} of their notes, but not exactly, so the duplicate")
        print("      was NOT removed. Check the page: if the tune really is"
              " printed more")
        print(f"      than once, notes.ly should hold only its first {period}"
              " line(s), and")
        print("      the difference is an OMR misread to find and fix.")
    print(f"  OMR notes per line: {info['note_counts']} (total {sum(info['note_counts'])})")
    census = info["census"]
    omr_total = sum(info["note_counts"])
    # The census counts every notehead printed in the band, so a tune printed
    # twice gives twice the OMR's total even when the de-duplication worked.
    # A clean integer ratio is that, not a fault; Psalm 103A was reported as
    # "112 printed, 56 read" when both numbers were right.
    printings = census_notes(census) / omr_total if omr_total else 0
    if printings > 1 and printings == int(printings):
        print(f"  PDF glyph census: {census} ({census_notes(census)} noteheads"
              f" = {int(printings)} x the {omr_total} read, so the tune is"
              f" printed {int(printings)}x)")
        per_statement = omr_total
    else:
        per_statement = census_notes(census) / info["statements"]
        print(f"  PDF glyph census: {census} ({per_statement:.0f} noteheads per statement)")
    if per_statement != omr_total:
        print(f"  *** notes.ly IS WRONG: the page prints {per_statement:.0f} noteheads,"
              f" the OMR read {omr_total}. ***")
        print("      The OMR has dropped or invented notes. The glyph census counts")
        print("      what is actually printed, so trust it and repair notes.ly by")
        print("      hand against the page before using it.")
    printed, found = info["printed_dots"], info["omr_dots"]
    agree = "agrees" if printed == found else "DISAGREES"
    print(f"  augmentation dots: {printed} printed, {found} from the OMR ({agree})")
    by_system = {}
    for sys_idx, note_idx in info["beam_hints"]:
        by_system.setdefault(sys_idx, []).append(note_idx)
    if by_system:
        where = "; ".join(f"line {k + 1} after note {', '.join(str(i + 1) for i in v)}"
                          for k, v in sorted(by_system.items()))
        print(f"  possible melismas (beamed noteheads): {where}")
        print("    -> confirm against the page; a melisma is written as a slur,"
              " e.g. `g8( a8)`")
    if info["notes_path"]:
        print(f"  wrote {info['notes_path']}")
    else:
        print("  *** THE OMR READ NO NOTES AT ALL. notes.ly was NOT written, so"
              " any existing one is intact. ***")
        print("      Rebuild the music from the page by hand. The glyph census"
              " above says how many")
        print("      noteheads to account for.")

    rtf_text = {}
    if args.rtf and args.heading and args.next_heading:
        rtf_text = rtf_verses(args.rtf, args.heading, args.next_heading)

    # Every verse of a song has the same number of lines. A last verse with
    # extra ones has usually swallowed the credit block printed beneath it --
    # though not always: Hymn A30 really does carry an "After last stanza:"
    # tag, and a refrain printed once under verse 1 makes that verse longer.
    counts = {n: len(v) for n, v in info["verses"].items()}
    if len(counts) > 2:
        modal = collections.Counter(counts.values()).most_common(1)[0][0]
        last = max(counts)
        if counts[last] > modal:
            print(f"  NOTE: verse {last} has {counts[last]} lines where the rest"
                  f" have {modal}. Check its last")
            print("        lines against the page -- credits printed under the"
                  " final verse can be")
            print("        read as part of it.")

    verses = info["verses"]
    if verses:
        tail = verses[max(verses)]
        m = TRAILING_CREDIT.search(tail[-1].strip()) if tail else None
        if m:
            print(f"  NOTE: the last verse ends \"...{m.group(0).strip()}\"."
                  " That trailing name is probably")
            print("        the credit block, which carries no date for the"
                  " credit filter to catch.")
            print("        Check the page; if so, it is not part of the verse.")

    for num in sorted(info["verses"]):
        pdf_lines = info["verses"][num]
        reconciled, warns, got = None, [], []
        if num in rtf_text and len(pdf_lines) == len(info["note_counts"]):
            lines, warns = syllabify_underlaid(pdf_lines, rtf_text[num])
            texts = format_lyricmode(lines)
            got = [len([s for s in t.split() if s != "--"]) for t in texts]
            # A verse is underlaid when the book actually split words into
            # syllables for it; a plain verse reconciles to its own words and
            # nothing more. Keep the result even when the syllable and note
            # counts disagree -- a line with fewer syllables than notes is the
            # normal shape of a melisma, not a failure, and the book's own
            # syllable structure is still the right starting point.
            if any(" -- " in t for t in texts):
                reconciled = texts
        if reconciled is None:
            counts = [len(syllables(ln)) for ln in pdf_lines]
            print(f"  verse {num}: {len(pdf_lines)} lines, tokens {counts}"
                  " (plain text: needs syllabifying)")
            continue
        exact = got == info["note_counts"]
        kind = "underlaid, reconciled with the RTF" if exact else \
               "underlaid, reconciled -- CHECK the flagged lines"
        print(f"  verse {num} ({kind}):")
        for text, want, have in zip(reconciled, info["note_counts"], got):
            flag = ""
            if have != want:
                flag = (f"   <-- {have} syllables over {want} notes"
                        f"{'; melisma?' if have < want else '; too many syllables'}")
            print(f"       {text}{flag}")
        for w in warns:
            print(f"     note: {w}")


if __name__ == "__main__":
    main()
