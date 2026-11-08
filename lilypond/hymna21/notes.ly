melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  f8( g8) a2 g4 f2 e4 e2 d4 d2 \break

  % Line 2
  g8( a8) bes2 a4 g2 f4 f2.( e2) \break

  % Line 3
  c4 a'2 g4 bes2 a4 d2 a4 c4( bes4) \break

  % Line 4
  g4 f2 c4 a'2 g4 f2.( f2) \bar "|."
}
