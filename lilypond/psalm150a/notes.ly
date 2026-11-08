melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d2 d4 e4 fis4 d4 fis4 g4 a1 \break

  % Line 2
  d,2 d4 e4 fis4 d4 fis4 g4 a1 \break

  % Line 3
  d4 cis4 b2 a2 d4 cis4 b2 a2\fermata \break

  % Line 4
  d2 d4 a4 a4 g4 fis4 g4 a1 \break

  % Line 5
  d2 d4 a4 a4 g4 fis4 g4 a1 \break

  % Line 6
  g4( fis4) e2 d2 g4( fis4) e2 d2 \break

  % Line 7
  d'4 cis4 b2 a2 d4 cis4 b2 a2 g4 fis4 e1. d1 \bar "|."
}
