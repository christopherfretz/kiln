// Mangling differential: an `alignof` in a signature, written before the
// definition of its opaque enumeration changes the alignment. clang names the
// function at the end of the unit, with the alignment of the definition
// (`Lm8`), whatever the value of the expression is elsewhere (WP-5906).
// GCC 16.1 uses the alignment of the declaration (`Lm1`).
enum E : char;
extern E object;
template <class T> void type(char (*)[alignof(E) + sizeof(T)]) {}
template <class T> void expression(char (*)[__alignof__(object) + sizeof(T)]) {}
template <class T> void dependent(char (*)[alignof(T) + sizeof(T)]) {}
enum __attribute__((aligned(8))) E : char { X };
void use() { type<char>(nullptr); expression<char>(nullptr); dependent<E>(nullptr); }
