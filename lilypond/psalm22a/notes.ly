melody = \relative c' {
  \clef treble
  \key c \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  c4 c4 e8( d8) c4 d4 e4 g8( f8) e4 \break

  % Line 2
  g4 c4. a8 g4 e4 d2. \break

  % Line 3
  b4 c4 e8( d8) c4 d4 e4 g8( f8) e4 \break

  % Line 4
  g4 a4. c8 c4 b4 c2. \break

  % Line 5
  c8( b8) a4 c4 g4 f8( e8) d4 g4 e4 \break

  % Line 6
  g4 a4. a8 g4 fis4 g2. \break

  % Line 7
  a8( b8) c4 b8( a8) g4 g4 a4 g8( f8) e4 \break

  % Line 8
  g4 a4. c8 c4 b4 c2. \bar "|."
}
