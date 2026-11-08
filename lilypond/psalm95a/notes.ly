melody = \relative c' {
  \clef treble
  \key g \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d4 g4 g4 a4 b2 d4 g,4 a4 fis4 g2 \break

  % Line 2
  a4 b4 a4 g4 fis2 g4 a4 g8( fis8) e4 d2 \break

  % Line 3
  fis4 g4 a4 b4 g4 e4 c'4 b4 a4 g4 d'2 \break

  % Line 4
  d,4 e4 fis4 g4 a4 d,4 b'4 e,4 a4 fis4 g2 \bar "|."
}
