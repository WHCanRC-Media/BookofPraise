melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  a4 d4 e4 fis2 d2 b4 d4 d2 \break

  % Line 2
  a4 d4 e4 fis2 d2 fis4 a4 a2 \break

  % Line 3
  d,4 fis4 a4 b2 a2 e4 fis4 d2 \break

  % Line 4
  b4 d4 fis4 e4 d4 b2 d2 d2 \break

  % Line 5
  d'4 d4 cis4 b2 a2 fis4 a4 a2 \break

  % Line 6
  d4 d4 cis4 b2 a2 b4 cis4 d2 \break

  % Line 7
  e4 d4 cis4 b2 a2 e4 fis4 d2 \break

  % Line 8
  b4 d4 fis4 e4 d4 b2 d2 d2 \break

  % Line 9
  b4 d4 fis4 e4 d4 b2 d2 d2. \bar "|."
}
