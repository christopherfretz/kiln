// [class.copy.ctor]/15: a copy of an array of arrays of unions copies the
// object representation of an element whose member's lifetime has ended; the
// other elements keep their active members (WP-1508, WP-5906).
//@ std: c++20
//@ skip(clang): "subobject 'i' is not initialized" for the ended member
union U { int i; char c; };
constexpr int ended() {
  using I = int;
  U a[2][2] = {{{1}, {2}}, {{3}, {4}}}, b[2][2] = {};
  a[1][0].i.~I();
  __builtin_memmove(&b, &a, sizeof a);
  return b[0][1].i + b[1][1].i;
}
static_assert(ended() == 6);
