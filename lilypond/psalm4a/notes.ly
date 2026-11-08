melody = \relative c' {
  \clef treble
  \key ees \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  ees4 ees4 f4 g4 aes4 bes4 bes4 g4 \break

  % Line 2
  g4 c4 bes4 bes4 a4 bes2. \break

  % Line 3
  bes4 g4 bes4 c4 bes4 aes4 g4 f4 \break

  % Line 4
  g4 f4 ees4 ees4 d4 ees2. \bar "|."
}
