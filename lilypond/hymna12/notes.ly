melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  c4 f4 f4. e8 f4 a4 a4( g4) \break

  % Line 2
  c4 c4 c4. bes8 a4 g4 a2 \break

  % Line 3
  c,4 f4 f4. e8 f4 a4 a4( g4) \break

  % Line 4
  c4 g4 g4. e8 e4 d4 c2 \break

  % Line 5
  c'4 c4 c4 f,4 bes4 a4 a4( g4) \break

  % Line 6
  c4 c4 c4 f,4 bes4 a4 a4( g4) \break

  % Line 7
  d'4 d4 d4 c4 bes4 a4 bes2 \break

  % Line 8
  g4 a8( bes8) c4. f,8 f4 g4 a2 \break

  % Line 9
  d4. d8 d4 c4 bes4 a4 bes2 \break

  % Line 10
  g4 a8( bes8) c4. f,8 f4 g4 f2 \bar "|."
}
