melody = \relative c' {
  \clef treble
  \key g \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d4 g4 d4 g4 a4 b4. a8 g4 \break

  % Line 2
  d4 e4 g4 g4 fis4 g2. \break

  % Line 3
  d4 g4 d4 g4 a4 b4. a8 g4 \break

  % Line 4
  b4 a4. a8 b4 cis4 d2. \break

  % Line 5
  d4 c4. b8 a4 d4 b4. a8 g4 \break

  % Line 6
  fis4 e4 fis4 g4 a4 b2. \break

  % Line 7
  d,4 g4. d8 e8( fis8) g8( a8) b4 c4 d4 \break

  % Line 8
  c4 b4 g4 g4 fis4 g2. \bar "|."
}
