melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  fis8 e8 d4 d4 fis8 a8 e4 e4 \break

  % Line 2
  fis8 a8 b4 a4 fis8 e8 d2 \break

  % Line 3
  fis8 e8 d4 d4 fis8 a8 e4 e4 \break

  % Line 4
  fis8 a8 b4 a4 fis8 e8 d2 \break

  % Line 5
  a'8 b16[( cis16]) d4 cis4 b8 a8 b8( a8) fis4 \break

  % Line 6
  a8 b16[( cis16]) d4 cis4 b8 a8 d2 \break

  % Line 7
  fis,8 e8 d4 d4 fis8 a8 e4 e4 \break

  % Line 8
  fis8 a8 b4 a4 fis8 e8 d2 \bar "|."
}
