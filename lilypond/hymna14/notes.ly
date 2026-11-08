melody = \relative c' {
  \clef treble
  \key bes \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  f4 f4 f4 d2. f4 f4 f4 g4 g4 ees2 g2 \break

  % Line 2
  r4 g4 g4 g4 f2. d4 f4 f4 ees4 ees4 d1 \break

  % Line 3
  r4 f4 f4 f4 d2. f4 f4 f4 g4 g4 ees2 g2 \break

  % Line 4
  r4 g4 g4 g4 f2. d4 f4 f4 ees4 ees4 d1 r4 \break

  % Line 5
  f4 f4 bes4 d2. c4 bes4. a8 bes4. g8 f1 \break

  % Line 6
  r4 bes4 bes4 a4 c,1 r4 ees4 g4 f4 d1 \break

  % Line 7
  r4 f4 f4 bes4 d2. c4 bes4. a8 bes4. g8 f1 \break

  % Line 8
  r4 bes4 a4 bes4 c2. d4 ees2 a,2 bes1 r4 \bar "|."
}
