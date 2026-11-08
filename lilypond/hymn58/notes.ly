melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  a'4 d4 cis4 b4 a4 a4 g4 fis4 \break

  % Line 2
  fis4 e4 d4 g4 fis4 e2. \break

  % Line 3
  fis4 g4 fis4 b4 a4 a4 g4 fis4 \break

  % Line 4
  d4 fis4 e4 d4 cis4 d2. \bar "|."
}
