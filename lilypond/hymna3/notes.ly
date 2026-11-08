melody = \relative c' {
  \clef treble
  \key g \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d4 g2 b8( g8) b2 a4 g2 e4 d2 \break

  % Line 2
  d4 g2 b8( g8) b2 a4 d2.( d2) \break

  % Line 3
  b4 d4.( b8) d8( b8) g2 d4 e4.( g8) g8( e8) d2 \break

  % Line 4
  d4 g2 b8( g8) b2 a4 g2.( g2) \bar "|."
}
