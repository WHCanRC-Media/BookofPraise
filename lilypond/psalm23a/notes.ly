melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  c4 a'2 bes8.[( g16]) c2 bes8( g8) f2 e4 f2 \break

  % Line 2
  a4 a4( g4) g4 b2 b4 c2 \break

  % Line 3
  a4 a4( bes4) a4 g2 a4 bes4( c4) bes4 a2 \break

  % Line 4
  a4 g4( bes4) d4 f,2 e4 f2 \bar "|."
}
