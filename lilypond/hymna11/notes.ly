melody = \relative c' {
  \clef treble
  \key g \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d4 e4 d4. g8 g8( fis8) g8( a8) b4 a4 \break

  % Line 2
  b4 g4 e4 c'4 b4 a4 g2 \break

  % Line 3
  d4 e4 d4. g8 g8( fis8) g8( a8) b4 a4 \break

  % Line 4
  b4 c4 d4 c8( a8) g4 fis4 g2 \break

  % Line 5
  a4. b8 c4 a4 b4. c8 d4 b4 \break

  % Line 6
  d4. d8 c8 b8 a8 g8 d'1 \break

  % Line 7
  d4. c8 b8( d8) c8( a8) g4 fis4 g2 \bar "|."
}
