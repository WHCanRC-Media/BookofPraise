melody = \relative c' {
  \clef treble
  \key d \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  d'2 cis4. b8 a2. g4 fis2 e2 d2. \break

  % Line 2
  a'4 b2. b4 cis2. cis4 d2. \break

  % Line 3
  d4 d4( cis4) b4( a4) a4.( g8 fis4) \break

  % Line 4
  d'4 d4( cis4) b4( a4) a4.( g8 fis4) \break

  % Line 5
  fis4 fis4 fis4 fis4 fis8( g8) a2. \break

  % Line 6
  g8( fis8) e4 e4 e4 e8( fis8) g2. \break

  % Line 7
  fis8( e8) d4( d'2) b4 a4.( g8 fis4) g4 fis2 e2 d1 \bar "|."
}
