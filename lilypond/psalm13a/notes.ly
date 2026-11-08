melody = \relative c' {
  \clef treble
  \key g \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d4 g2 e4 d2 g8( a8) b2 a4 g2 \break

  % Line 2
  b4 d2 b8( a8) g2 b4 a2.( a2) \break

  % Line 3
  d4 b2 a4 g2 b4 c2 b4 a2 \break

  % Line 4
  b4 d,4( e4) g8( a8) b2 a4 g2.( g2) \bar "|."
}
