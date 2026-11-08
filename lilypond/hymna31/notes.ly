melody = \relative c' {
  \clef treble
  \key a \major
  \cadenzaOn
  \omit Staff.TimeSignature

  % Line 1
  e4 a4 gis4 a2 b4 e,4( fis4) gis4 a2. \break

  % Line 2
  a4 gis4 fis4 b2 gis4 gis8[( fis8] e4) dis4 e2 \break

  % Line 3
  e4 e2 a4 a4( gis4) fis4 e2 cis'4 cis4( b4) \break

  % Line 4
  a4 gis2 d'4 d4( cis4) b4 a4( b4) gis4 a2. \bar "|."
}
