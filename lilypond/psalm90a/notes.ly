melody = \relative c' {
  \clef treble
  \key g \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  b'4 a4 g4 g4( fis4) g4 a4( e4) fis4 g2. \break

  % Line 2
  g4 fis4 e4 d2 g4 g4( fis4) g4 a2. \break

  % Line 3
  b4 a4 g4 g4( fis4) g4 a4( e4) fis4 g2. \break

  % Line 4
  g4 fis4 e4 d2 b'4 a4( b4) a4 g2. \break

  % Line 5
  c4 c4 c4 b2 b4 a2 a4 b2. \break

  % Line 6
  b4 a4 g4 e2 g4 a2 a4 g2. \bar "|."
}
