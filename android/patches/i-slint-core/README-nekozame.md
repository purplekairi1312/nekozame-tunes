Slint's core, version 1.19.0 from crates.io, with one change for nekozame-tunes (marked
"nekozame-tunes:" in items/flickable.rs):

- A Flickable that scrolls one way only takes a drag only when it goes mostly that way. Before,
  a page that scrolls up and down took any drag past a few pixels, so swiping a shelf or grid
  sideways scrolled the page instead.

Slint's licence is unchanged (LICENSES/). Drop this copy once Slint does the same.
