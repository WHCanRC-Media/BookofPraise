melody = \relative c' {
  \clef treble
  \key ees \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  g'2 g4 f4 ees2 bes'2 c4 bes4 bes4 aes4 g1 \break

  % Line 2
  g2 aes4 bes4 c2 bes2 aes4 f4 g4 a4 bes1 \break

  % Line 3
  g2 g4 f4 ees2 bes'2 bes4 aes4 aes4 g4 f1 \break

  % Line 4
  f2 g4 aes4 g4 f4 ees4 aes4 g2 f2 ees1 \bar "|."
}
