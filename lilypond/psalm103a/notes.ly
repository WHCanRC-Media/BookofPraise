melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d8 e8 fis4. d8 e4 fis4 d2 \break

  % Line 2
  fis4 a4 b4. a8 a4 fis4 e2. \break

  % Line 3
  d8 e8 fis4. d8 e4 fis4 d2 \break

  % Line 4
  b'4 a4 a4 fis4 e4. d8 d2. \break

  % Line 5
  d'8 cis8 b4. a8 a4 fis4 a2. \break

  % Line 6
  d8 cis8 b4. a8 a4 fis4 e2. \break

  % Line 7
  d8 e8 fis4. d8 e4 fis4 d2 \break

  % Line 8
  b'4 a4 a4 fis4 e4. d8 d2. \bar "|."
}
