melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  f4 f4 f8( c8) f8( a8) c4 bes4 a2 \break

  % Line 2
  a4 a4 a8( g8) bes8( g8) f4 e8( g8) f2 \break

  % Line 3
  a4 a4 g4 g8( a8) bes4 c4 bes4( a4) \break

  % Line 4
  c4 c4 d4 c4 c8( bes8) bes8( a8) a4( g4) \break

  % Line 5
  f4 g4 a4 bes8( g8) f4 e4 f2 \bar "|."
}
