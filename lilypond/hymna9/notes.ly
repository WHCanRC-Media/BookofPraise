melody = \relative c' {
  \clef treble
  \key f \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  f2 g4 f4.( g8) a4 bes2 a4 g4( f4) g4 \break

  % Line 2
  c2 bes4 a2 a4 g4( f4) g4 f2. \break

  % Line 3
  f2 g4 f4.( g8) a4 bes2 a4 g4( f4) g4 \break

  % Line 4
  c2 bes4 a2 a4 g4( f4) g4 f2. \break

  % Line 5
  c'2 c4 c4( bes4) a4 bes2 bes4 bes4( a4) g4 \break

  % Line 6
  a2 a4 a4( bes4) c4 c4( bes4) a4 g2. \break

  % Line 7
  c4( a4) c4 bes4( g4) bes4 a4( f4) a4 g8[( a8 bes8 a8]) g4 \break

  % Line 8
  c2 c4 d4( c4) bes4 a2 g4 f2. \bar "|."
}
