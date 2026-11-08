melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  f2 f4 g4 a2 g4( a4) bes2 a4( g4) a1 \break

  % Line 2
  a2 a4 a4 bes2 a4( g4) f2 e4( f4) g1 \break

  % Line 3
  f2 f4 g4 a2 g4( a4) bes2 a4( g4) a1 \break

  % Line 4
  a2 a4 a4 g2 f2 g2 a4( g4) f1 \bar "|."
}
