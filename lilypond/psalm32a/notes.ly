melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  a'4 a4 a4 g4. g8 f2 f4 \break

  % Line 2
  f4 bes4. bes8 a4 bes4 g2. \break

  % Line 3
  g4 c4. c8 bes4 bes4 a2 g4 \break

  % Line 4
  g4 f4 f4 e8( f8) g8( e8) f2. \break

  % Line 5
  f4 f4. f8 f4 g4 a2 a4 \break

  % Line 6
  f4 f4. f8 f4 g4 a2. \break

  % Line 7
  a8( bes8) c4 c4 d4. c8 c2 bes4 \break

  % Line 8
  bes4 a4 a4 g4. f8 f2. \bar "|."
}
