melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  fis4 a4 g4 fis4 e4 d4 d4 cis4 \break

  % Line 2
  d4 d4 e4 fis4 fis4 gis4 a2 \break

  % Line 3
  d4 a4 b4 a4 g4 fis4 e4 d4 \break

  % Line 4
  d8( e8) fis4 e8( b8) cis4 d1 \bar "|."
}
