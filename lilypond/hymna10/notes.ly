melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d4 d8 d8 fis4 fis4 b2. \break

  % Line 2
  b4 a4 d,4 g4 fis4 e2. \break

  % Line 3
  e4 fis4 a4 b4 a4 gis4 fis8( e8) a4 \break

  % Line 4
  d4 cis4 d4 b4 b4 a2. \break

  % Line 5
  a4 a4 fis4 e4 d4 b'2. \break

  % Line 6
  b4 b4 gis4 fis4 e4 cis'2. \break

  % Line 7
  cis4 d4. cis8 b4 a4 g4 e4 fis4 \break

  % Line 8
  a4 g4 fis4 e4 e4 d1 \bar "|."
}
