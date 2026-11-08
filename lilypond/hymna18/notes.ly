melody = \relative c' {
  \clef treble
  \key bes \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  f4 f4 f4 d4 bes'4 bes4 a2 \break

  % Line 2
  g4 g4 f4 bes4 a4 g4 f2 \break

  % Line 3
  f4 f4 f4 d4 bes'4 bes4 bes4 \break

  % Line 4
  bes8. c16 d2 c4 bes8. g16 g2 f2 \bar "|."
}
