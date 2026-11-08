melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  c'4 a4 f4 g4( f4) e4 f2. \break

  % Line 2
  f4 g4 a4 bes8[( c8] bes4) a4 g2. \break

  % Line 3
  c4 a4 f4 c2. \break

  % Line 4
  g'4 a4 bes4 a4. g8 f4 \break

  % Line 5
  g4 a4 bes4 a4. g8 f4 \break

  % Line 6
  f4 a4 c4 c4. d8 c4 \break

  % Line 7
  bes4 a4 g4 f2. \bar "|."
}
