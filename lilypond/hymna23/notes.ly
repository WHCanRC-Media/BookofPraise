melody = \relative c' {
  \clef treble
  \key c \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  e4 a4 g4 f4 e4 d2 e4 \break

  % Line 2
  b'4 c4 c4 b8( a8) b4 a2. \break

  % Line 3
  e4 a4 g4 f4 e4 d2 e4 \break

  % Line 4
  b'4 c4 c4 b8( a8) b4 a2. \break

  % Line 5
  c4 b8( a8) g4 a4 b4 c2 c4 \break

  % Line 6
  g4 a4 g4 f4 f4 e2. \break

  % Line 7
  c'4 b8( c8) d4 c4 b4 a2 b4 \break

  % Line 8
  e,4 f4 e4 d4 g4 e2. \bar "|."
}
