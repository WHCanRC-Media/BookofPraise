melody = \relative c' {
  \clef treble
  \key c \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  g'4 g2 f4 e4 e2 d4 e4 f4( a4) g4 f4 e2. \break

  % Line 2
  g4 c2 b4 a4 a2 g4 f4 g2. \break

  % Line 3
  g4 c2 c4 b4 a2 a4 a4 d2 d4 c4 b2 \break

  % Line 4
  a4 g4 c2 c4 c4 c2 b4. c8 c2 \break

  % Line 5 (refrain)
  g4 g4 g1( g2) g4 g4 g1( g2) \break

  % Line 6 (refrain)
  e4 g4 a2 a4 c4 c2 b4. c8 c2. \bar "|."
}
