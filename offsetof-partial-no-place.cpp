// kiln++ -std=c++20 -fsyntax-only -fkiln-written-ref-keys, with KILN_VERIFY_WRITTEN_REFS=1 in the environment.
// Main 391fc8439, levels 22 and 19: "kiln internal check failed (written-reference ranges): key 0
// (PartialMatch, Substituted) is marked PLACE_INCOMPLETE (unplaced)", exit 1.
// Passes with sizeof(S<int *>) in place of the offsetof, and with a primary template in place of the
// partial specialization.
template <class T> struct S;
template <class T> struct S<T *> { char c; int i; };
unsigned long o = __builtin_offsetof(S<int *>, i);
