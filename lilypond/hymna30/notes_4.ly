melody = \relative c' {
  \clef treble
  \key c \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  r4 c4 c4 e4 e2. e4 e4 d4 d4 c4 c2 a2 \break

  % Line 2
  r4 c4 c4 e4 e2. e4 e4 c4 g'4 e4 d1 \break

  % Line 3
  r4 c4 c4 e4 e2. e4 e4 d4 d4 c4 c2 a2 \break

  % Line 4
  r4 c4 c4 e4 e2. e4 e4 d4 d4. c8 c1 \break

  % Line 5
  r4 e4 e4 a4 a2. a4 a4 g4 g4 f4 e4( g4) g2 \break

  % Line 6
  r2 c4 b4 a2. g4 g4 g4 g4 e4 d1 \break

  % Line 7
  e4 d4 c2 c4 d4 d2 d4 e4 e2 c'4 b4 a2 \break

  % Line 8
  g4 f4 e2 c4 d4 d2. c4 c1 \break

  % Line 9
  r2 e4 d4 c2 c4 d4 d2 d4 e4 e2 c'4 b4 a2 \break

  % Line 10
  g4 f4 e2 c4 d4 d2. c4 c1 \break

  % Line 11
  r2 g'4 f4 e2 c4 d4 d2. c4 c1 \bar "|."
}
