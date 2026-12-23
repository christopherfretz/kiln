using info = decltype(^^int);
struct S { S& operator=(int); operator int() const; int operator()(int); bool operator==(const S&) const; };
S operator+(S, S);
int operator""_x(unsigned long long);
namespace q { struct Q { }; Q operator-(Q, Q); int operator""_y(unsigned long long); }
constexpr info a1 = ^^operator+;       S (*c1)(S, S) = &operator+;
constexpr info a2 = ^^S::operator();   int (S::*c2)(int) = &S::operator();
constexpr info a4 = ^^operator""_x;    int (*c4)(unsigned long long) = &operator""_x;
constexpr info a5 = ^^q::operator-;    q::Q (*c5)(q::Q, q::Q) = &q::operator-;
constexpr info a6 = ^^S::operator==;   bool (S::*c6)(const S&) const = &S::operator==;
constexpr info a7 = ^^q::operator""_y; int (*c7)(unsigned long long) = &q::operator""_y;
constexpr info a8 = ^^::operator+;     S (*c8)(S, S) = &::operator+;
