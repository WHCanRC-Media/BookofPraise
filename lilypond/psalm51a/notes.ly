melody = \relative c' {
  \clef treble
  \key ees \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  ees4 ees4 f4 g4 aes4. aes8 g2 \break

  % Line 2
  ees4 ees4 f4 g4 f4 f4 ees2 \break

  % Line 3
  ees4 g4 bes4 bes4 c4 c4 bes2 \break

  % Line 4
  ees,4 g4 bes4 bes4 c4 c4 bes2 \break

  % Line 5
  ees,4 ees4 f4 g4 aes4. aes8 g2 \break

  % Line 6
  ees4 f4 g4 f4 ees4 d4 ees2 \bar "|."
}
