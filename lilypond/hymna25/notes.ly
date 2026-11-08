melody = \relative c' {
  \clef treble
  \key c \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  c4 g'4 e4 e8 g8 a4. g8 g4 \break

  % Line 2
  c8 b8 a4. g8 g4 c,8 d8 e4. d8 d2 \break

  % Line 3
  c4 g'4 e4 e8 g8 a4. g8 g4 \break

  % Line 4
  c8 b8 a4. g8 g4 f8 e8 d4.( c8) c4 \break

  % Line 5
  g'8 c8 b4 d4 c4 g8 c,8 a'4. g8 g4 \break

  % Line 6
  g8 c8 b4 d4 c4 g8 c,8 a'4 g8( e8) d2 \break

  % Line 7
  c4 g'4 e4 e8 g8 a4. g8 g4 \break

  % Line 8
  c8 b8 a4. g8 g4 f8 e8 d4.( c8) c2 \bar "|."
}
