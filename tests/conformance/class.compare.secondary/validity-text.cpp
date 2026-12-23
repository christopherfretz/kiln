// [class.compare.secondary]/2: the whole text of the diagnostics that name
// the class, at global scope (WP-5610): a private member of a base. The other
// cases are in validity-*.cpp and unusable-result-text.cpp.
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
