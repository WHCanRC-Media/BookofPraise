melody = \relative c' {
  \clef treble
  \key bes \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  f4 bes4. bes8 a4 g4 f2. \break

  % Line 2
  g8( a8) bes4 c4 d4 c8( bes8) c2. \break

  % Line 3
  f,4 d'4. c8 bes4 a4 g4( a4 bes4) \break

  % Line 4
  d4 c4. c8 d4 c4 f,2. \break

  % Line 5
  f4 g4. g8 g4 g4 a4. a8 a4 \break

  % Line 6
  a4 bes2 b2 c4( d4 ees4) c4 bes2 a2 bes2. \bar "|."
}
