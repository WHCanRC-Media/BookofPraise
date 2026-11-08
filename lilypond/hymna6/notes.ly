melody = \relative c' {
  \clef treble
  \key c \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  c2 c4 d4 e2. f4 g4 e4 f4 g4 a1 \break

  % Line 2
  g2 a4 b4 c4 d4 e4 d4 c2 b2 c1 \break

  % Line 3
  c2 e4 g,4 a2. g4 a4 b4 c4 d4 b1 \break

  % Line 4
  b2 c4 b4 a4 gis4 a4 b4 c2 b2 a1 \break

  % Line 5
  a2 g4 f4 e2 c2 f4 e4 d4 c4 g'2. \break

  % Line 6
  g4 a2 b2 c4 d4 e4 d4 c2 b2 c1 \bar "|."
}
