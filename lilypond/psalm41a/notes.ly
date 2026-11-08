melody = \relative c' {
  \clef treble
  \key bes \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d2 d4 d4 ees2 d2 g4 f4 ees4 ees4 d1 \break

  % Line 2
  bes'2 a4 g4 f2 g2 a4 f4 g4 g4 f1 \break

  % Line 3
  f2 f4 f4 a2 g2 f4 g4 a4 bes4 c1 \break

  % Line 4
  d2 c4 bes4 a4 g4 f4 bes4 f2 f2 f1 \bar "|."
}
