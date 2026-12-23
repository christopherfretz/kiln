using info = decltype(^^int);
struct S { S& operator=(int); operator int() const; };
constexpr info a3 = ^^S::operator int; int (S::*c3)() const = &S::operator int;
using I = int;
constexpr info a4 = ^^S::operator I; int (S::*c4)() const = &S::operator I;
