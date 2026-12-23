// [class.compare.secondary]/2: the whole text of the diagnostics that name
// the class, at global scope (WP-5610): a private member of a base, and a
// comparison ambiguous with its own reversed form, which is accepted with the
// warning its written form draws. The other cases are in validity-*.cpp.
//@ verify
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
struct NB { int v; private: bool operator==(const NB&) const; };
// expected-note@-1 2 {{declared private here}}
struct NL : NB { bool operator!=(const NL&) const = default; };
// expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because it would invoke a private 'operator==' member of 'NB'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
struct NF : NB { friend bool operator!=(const NF&, const NF&) = default; };
// expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because it would invoke a private 'operator==' member of 'NB'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
struct NG; struct NA { NA(const NG&); }; bool operator==(const NG&, NA);
// expected-note@-1 {{ambiguity is between a regular call to this operator and a call with the argument order reversed}}
struct NG { bool operator!=(const NG&) const = default; };
// expected-warning@-1 {{ISO C++20 considers use of overloaded operator '!=' (with operand types 'const NG' and 'const NG') to be ambiguous despite there being a unique best viable function}}
bool use(const NG& a, const NG& b) { return a != b; }
// expected-note@-1 {{in defaulted equality comparison operator for 'NG' first required here}}
struct TB { int v; private: std::strong_ordering operator<=>(const TB&) const; };
// expected-note@-1 2 {{declared private here}}
struct TL : TB { bool operator<(const TL&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator<' is implicitly deleted because it would invoke a private 'operator<=>' member of 'TB'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
struct TF : TB { friend bool operator<(const TF&, const TF&) = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator<' is implicitly deleted because it would invoke a private 'operator<=>' member of 'TB'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
struct TG; struct TA { TA(const TG&); }; std::strong_ordering operator<=>(const TG&, TA);
// expected-note@-1 {{ambiguity is between a regular call to this operator and a call with the argument order reversed}}
struct TG { bool operator<(const TG&) const = default; };
// expected-warning@-1 {{ISO C++20 considers use of overloaded operator '<' (with operand types 'const TG' and 'const TG') to be ambiguous despite there being a unique best viable function}}
bool use(const TG& a, const TG& b) { return a < b; }
// expected-note@-1 {{in defaulted relational comparison operator for 'TG' first required here}}
