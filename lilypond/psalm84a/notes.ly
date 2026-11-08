melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d4 d4 cis8( d8) e4 e4 e4 d2 \break

  % Line 2
  fis4 fis4 e8( fis8) g4 e4 cis2. \break

  % Line 3
  d4 d4 cis8( d8) fis4 a4 a2 g4 \break

  % Line 4
  fis4 e4 fis8( g8) fis4. e8 d2. \break

  % Line 5
  a'4 d4. cis8 b4 fis4 a2 g4 \break

  % Line 6
  fis4 e4 d'4 d4 cis8( b8) a2. \break

  % Line 7
  fis4 fis4 e8( fis8) d4 fis8( a8) a2 g4 \break

  % Line 8
  fis4 e4 d4 cis4 d8( e8) d2. \bar "|."
}
