melody = \relative c' {
  \clef treble
  \key g \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  g'4 g2 d4 g4 a2 d,2 b'4 a4 b4 c4 b2 a2. \break

  % Line 2
  g4 g2 fis4 e4 fis4( g4) a4 b4 fis2( e4.) d8 d2. \break

  % Line 3
  d'2 c4 b4 c2 b2. b4 a4 b4 g4 a4 fis4.( e8) d4 \break

  % Line 4
  g4 g4 fis4 g4 a4 g2 d4 b'4 b4 a4 b4 c4 b2 a4 \break

  % Line 5
  b4 c4 b4 a4 g4 fis2 g4( c4) b2( a4.) g8 g2. \bar "|."
}
