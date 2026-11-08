melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  a'4 a4. f8 g4 a4 g4 f4 d2. \break

  % Line 2
  c4 c4. f8 f4 a4 a2 g2. \break

  % Line 3
  f4 a4. f8 g4 a4 g4 f4 d2. \break

  % Line 4
  c4 c4. f8 f4 a4 g2 f2 r4 \break

  % Line 5
  c'4 c4. a8 bes4 c4 bes4 a4 f2. \break

  % Line 6
  c'4 c4. a8 bes4 a4 a4.( g8) g2 r4 \break

  % Line 7
  f4 a4. f8 g4 a4 g4 f4 d2. \break

  % Line 8
  c4 c4. f8 f4 a4 g2 f2. \bar "|."
}
