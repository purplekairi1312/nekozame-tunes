Slint's Android backend, version 1.19.0 from crates.io, with three changes for nekozame-tunes
(marked "nekozame-tunes:" in java/SlintAndroidJavaHelper.java and javahelper.rs):

- A one-line field tells the keyboard its action: a search field shows the search key, others Done.
- Back that Slint's window doesn't take goes to the activity's onBackPressed (the app closes
  what's open there), not straight to finish().
- The keyboard's action key, and an Enter some keyboards send as a typed newline, reach Slint as
  an Enter key press, so the field's `accepted` runs. Before, the newline became a space.

Slint's licence is unchanged (LICENSES/). Drop this copy once Slint does the same.
