melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  a'2 f4 g4 a2 c2 bes4 a4 a4 g4 f1 \break

  % Line 2
  a2 a4 g4 c2 g2 a4 g4 g4 f4 e1 \break

  % Line 3
  f2 f4 f4 bes2 a2 c4. a8 g4 f4 e1 \break

  % Line 4
  f2 g4 f4 f4 g4 a4 bes4 a2 g2 f1 \bar "|."
}
