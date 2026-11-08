melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d2 fis4 g4 a2 d2 cis4 b4 a2 \break

  % Line 2
  b4.( a8) g4 fis4 e2 fis4( g4) e2 d2 \break

  % Line 3
  d2 fis4 g4 a2 d2 cis4 b4 a2 \break

  % Line 4
  b4.( a8) g4 fis4 e2 fis4( g4) e2 d2 \break

  % Line 5
  d'2 cis4 b4 a2 d2 cis4 b4 a2 \break

  % Line 6
  a2 d,4 e4 fis2 d2 fis4 gis4 a2 \break

  % Line 7
  a2 b4 g4 e2 fis4( g4) e2 d2 \bar "|."
}
