melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d8( e8) fis4 fis4 fis4 fis4 fis2 d4 \break

  % Line 2
  d4 e4 e4 cis4 cis4 d2. \break

  % Line 3
  d8( e8) fis4 fis4 fis4 fis4 fis2 d4 \break

  % Line 4
  d4 e4 e4 cis4 cis4 d2. \break

  % Line 5
  a'4 d4 d4 cis4 b4 a2 fis4 \break

  % Line 6
  fis4 g4 a8( g8) fis4 g8( fis8) e2. \break

  % Line 7
  fis8( g8) a4 a4 a4 a4 b4( cis4) d4 \break

  % Line 8
  b4 a4 g4 fis4 e4 d2. \bar "|."
}
