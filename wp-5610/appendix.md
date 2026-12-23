Each block: the `!=` form of the row (or its only form), then clang 22 at C++20 (`-c`), error/warning/note lines only.

**d01_ne_none_in**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:53: note: replace 'default' with 'delete'
3:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
2:24: note: explicitly defaulted function was implicitly deleted here
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d01_ne_none_friend**
```
#include <compare>
struct L { int v; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:31: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:31: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:64: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:31: note: candidate function has been implicitly deleted
```

**d01_ne_none_out**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const; };
bool L::operator!=(const L&) const = default;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:9: error: defaulting this equality comparison operator would delete it after its first declaration
3:9: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d01_ne_none_nonmem**
```
#include <compare>
struct L { int v; friend bool operator!=(const L&, const L&); };
bool operator!=(const L&, const L&) = default;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:6: error: defaulting this equality comparison operator would delete it after its first declaration
3:6: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d02_ne_samename_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&); bool operator!=(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:53: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:53: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:24: note: explicitly defaulted function was implicitly deleted here
2:53: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d02_ne_samename_only**
```
#include <compare>
struct L; bool operator!=(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:53: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:24: note: explicitly defaulted function was implicitly deleted here
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d02_ne_samename_after_primary**
```
#include <compare>
struct L; bool operator!=(const L&, const L&); bool operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:53: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:24: note: explicitly defaulted function was implicitly deleted here
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d03_ne_ambig_member_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; bool operator==(const L&) const; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:57: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:57: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:16: note: candidate function
3:24: note: candidate function
3:86: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:57: note: explicitly defaulted function was implicitly deleted here
3:57: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:16: note: candidate function
3:24: note: candidate function
```

**d03_ne_ambig_member_friend**
```
#include <compare>
struct L { int v; bool operator==(const L&) const; friend bool operator==(const L&, const L&); friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:108: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:108: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:24: note: candidate function
2:64: note: candidate function
2:141: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:24: note: candidate function
2:24: note: candidate function (with reversed parameter order)
2:64: note: candidate function
2:108: note: candidate function has been implicitly deleted
```

**d04_ne_ambig_two_ns**
```
#include <compare>
namespace n { struct L; }
namespace m { struct B { int v; }; bool operator==(const n::L&, const n::L&); }
namespace n { bool operator==(const L&, const L&);
struct L : m::B { bool operator!=(const L&) const = default; }; }
using n::L;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
5:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
5:24: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
3:41: note: candidate function
4:20: note: candidate function
5:53: note: replace 'default' with 'delete'
7:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
5:24: note: explicitly defaulted function was implicitly deleted here
5:24: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
3:41: note: candidate function
4:20: note: candidate function
```

**d05_ne_private_base**
```
#include <compare>
struct B { int v; private: bool operator==(const B&) const; };
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:21: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:21: note: defaulted 'operator!=' is implicitly deleted because it would invoke a private 'operator==' member of 'B'
2:33: note: declared private here
3:50: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:21: note: explicitly defaulted function was implicitly deleted here
3:21: note: defaulted 'operator!=' is implicitly deleted because it would invoke a private 'operator==' member of 'B'
2:33: note: declared private here
```

**d05_ne_protected_base**
```
#include <compare>
struct B { int v; protected: bool operator==(const B&) const; };
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d05_ne_private_base_nonmember_too**
```
#include <compare>
struct L; struct B { int v; private: bool operator==(const B&) const; };
bool operator==(const B&, const L&);
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
4:56: warning: ISO C++20 considers use of overloaded operator '!=' (with operand types 'const L' and 'const L') to be ambiguous despite there being a unique best viable function [-Wambiguous-reversed-operator]
5:45: note: in defaulted equality comparison operator for 'L' first required here
3:6: note: ambiguity is between a regular call to this operator and a call with the argument order reversed
```

**d06_ne_deleted_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&) = delete;
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:24: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:16: note: 'operator==' has been explicitly marked deleted here
3:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:24: note: explicitly defaulted function was implicitly deleted here
3:24: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:16: note: 'operator==' has been explicitly marked deleted here
```

**d06_ne_deleted_hidden**
```
#include <compare>
struct L { int v; friend bool operator==(const L&, const L&) = delete; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:84: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:84: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:31: note: 'operator==' has been explicitly marked deleted here
2:117: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:31: note: candidate function has been explicitly deleted
2:84: note: candidate function has been implicitly deleted
```

**d06_ne_deleted_member**
```
#include <compare>
struct L { int v; bool operator==(const L&) const = delete; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:73: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:73: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:24: note: 'operator==' has been explicitly marked deleted here
2:106: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:24: note: candidate function has been explicitly deleted
2:24: note: candidate function (with reversed parameter order) has been explicitly deleted
2:73: note: candidate function has been implicitly deleted
```

**d07_ne_int_nonmember**
```
#include <compare>
struct L; int operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: warning: ISO C++20 requires return type of selected 'operator==' function for rewritten '!=' comparison to be 'bool', not 'int' [-Wrewrite-not-bool]
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:15: note: declared here
```

**d07_ne_int_member**
```
#include <compare>
struct L { int v; int operator==(const L&) const; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:102: warning: ISO C++20 requires return type of selected 'operator==' function for rewritten '!=' comparison to be 'bool', not 'int' [-Wrewrite-not-bool]
3:45: note: in defaulted equality comparison operator for 'L' first required here
2:23: note: declared here
```

**d07_ne_struct_nonmember**
```
#include <compare>
struct L; struct X {}; X operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: error: return type 'X' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:26: note: declared here
```

**d07_ne_booltype_nonmember**
```
#include <compare>
struct L; struct X { operator bool() const; }; X operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: error: return type 'X' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:50: note: declared here
```

**d07_ne_void_nonmember**
```
#include <compare>
struct L; void operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: error: return type 'void' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:16: note: declared here
```

**d09_ne_wrong_return**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; int operator!=(const L&) const = default; };
int main() {}
```
```
3:23: error: return type for defaulted equality comparison operator must be 'bool', not 'int'
```

**d10_ne_conversion_only**
```
#include <compare>
struct L { int v; operator int() const; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:46: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:19: note: defaulted 'operator!=' is implicitly deleted because a builtin comparison function using this conversion would be the best match for the comparison
2:75: note: replace 'default' with 'delete'
3:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
2:46: note: explicitly defaulted function was implicitly deleted here
2:19: note: defaulted 'operator!=' is implicitly deleted because a builtin comparison function using this conversion would be the best match for the comparison
```

**d10_ne_conversion_and_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; operator int() const; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d11_ne_constexpr_from_nonconstexpr**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; constexpr bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:19: error: defaulted definition of equality comparison operator cannot be declared constexpr because it invokes a non-constexpr comparison function
2:16: note: non-constexpr comparison function declared here
```

**d12_ne_nonconst_params_only**
```
#include <compare>
struct L; bool operator==(L&, L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:16: note: candidate function not viable: 1st argument ('const L') would lose const qualifier
3:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:24: note: explicitly defaulted function was implicitly deleted here
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:16: note: candidate function not viable: 1st argument ('const L') would lose const qualifier
```

**d13_ne_declared_after**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const = default; };
bool operator==(const L&, const L&);
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
2:24: note: explicitly defaulted function was implicitly deleted here
```

**d14_ne_heterogeneous_ambig**
```
#include <compare>
struct L; struct A { A(const L&); }; bool operator==(const L&, A);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: warning: ISO C++20 considers use of overloaded operator '!=' (with operand types 'const L' and 'const L') to be ambiguous despite there being a unique best viable function [-Wambiguous-reversed-operator]
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:43: note: ambiguity is between a regular call to this operator and a call with the argument order reversed
```

**d15_ne_constraint_fails**
```
#include <compare>
struct L; template <class T> requires (sizeof(T) > 1000) bool operator==(const T&, const T&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:63: note: candidate template ignored: constraints not satisfied [with T = L]
2:40: note: because 'sizeof(L) > 1000' (4 > 1000) evaluated to false
3:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:24: note: explicitly defaulted function was implicitly deleted here
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:63: note: candidate template ignored: constraints not satisfied [with T = L]
2:40: note: because 'sizeof(L) > 1000' (4 > 1000) evaluated to false
```

**d16_ne_worse_samename_base**
```
#include <compare>
struct B { int v; }; struct L; bool operator!=(const B&, const B&); bool operator==(const L&, const L&);
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d17_ne_better_samename**
```
#include <compare>
struct B { int v; }; struct L; bool operator!=(const L&, const L&); bool operator==(const B&, const B&);
struct L : B { bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:21: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:37: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:50: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:21: note: explicitly defaulted function was implicitly deleted here
2:37: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d18_ne_hidden_by_inner_ns**
```
#include <compare>
namespace n { struct L; }
bool operator==(const n::L&, const n::L&);
namespace n { struct Q {}; bool operator==(Q, Q);
struct L { int v; bool operator!=(const L&) const = default; }; }
using n::L;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
5:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
5:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
4:33: note: candidate function not viable: no known conversion from 'const L' to 'Q' for 1st argument
5:53: note: replace 'default' with 'delete'
7:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
5:24: note: explicitly defaulted function was implicitly deleted here
5:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
4:33: note: candidate function not viable: no known conversion from 'const L' to 'Q' for 1st argument
```

**d19_ne_unused**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
int main() {}
```
```
(accepted, no diagnostic)
```

**d19_ne_unused_friend_member**
```
#include <compare>
struct L { int v; bool operator==(const L&) const; friend bool operator!=(const L&, const L&) = default; };
int main() {}
```
```
(accepted, no diagnostic)
```

**d19_ne_unused_none**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const = default; };
int main() {}
```
```
2:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:53: note: replace 'default' with 'delete'
```

**d20_ne_byvalue_nonconst_member**
```
#include <compare>
struct L { int v; bool operator==(L&); friend bool operator!=(L, L) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d21_ne_noexcept**
```
#include <compare>
struct L; bool operator==(const L&, const L&) noexcept; struct K; bool operator==(const K&, const K&);
struct L { int v; bool operator!=(const L&) const = default; };
struct K { int v; bool operator!=(const K&) const = default; };
extern L l; extern K k;
static_assert(noexcept(l != l)); static_assert(!noexcept(k != k));
int main() {}
```
```
(accepted, no diagnostic)
```

**d22_ne_constexpr**
```
#include <compare>
struct L; constexpr bool operator==(const L&, const L&); struct K; bool operator==(const K&, const K&);
struct L { int v; bool operator!=(const L&) const = default; };
constexpr bool operator==(const L&, const L&) { return true; }
struct K { int v; bool operator!=(const K&) const = default; };
constexpr L l{1}; constexpr K q{1};
static_assert((l != l) == false);
constexpr bool z = q != q;
int main() {}
```
```
8:16: error: constexpr variable 'z' must be initialized by a constant expression
8:22: note: non-constexpr function 'operator!=' cannot be used in a constant expression
5:24: note: declared here
```

**d23_ne_ct_none**
```
#include <compare>
template <class T> struct S { T v; bool operator!=(const S&) const = default; }; using L = S<int>;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:45: error: object of type 'const L' (aka 'const S<int>') cannot be compared because its 'operator!=' is implicitly deleted
2:41: note: explicitly defaulted function was implicitly deleted here
2:41: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'S<int>'
```

**d23_ne_ct_ambig**
```
#include <compare>
template <class T> struct S; template <class T> bool operator==(const S<T>&, const S<T>&);
template <class T> struct S { T v; bool operator==(const S&) const; friend bool operator!=(const S&, const S&) = default; }; using L = S<int>;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d23_ne_ct_deleted**
```
#include <compare>
template <class T> struct S { T v; bool operator==(const S&) const = delete; friend bool operator!=(const S&, const S&) = default; }; using L = S<int>;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:45: error: overload resolution selected deleted operator '!='
2:41: note: candidate function has been explicitly deleted
2:41: note: candidate function (with reversed parameter order) has been explicitly deleted
2:90: note: candidate function has been implicitly deleted
```

**d23_ne_ct_samename**
```
#include <compare>
template <class T> struct S; bool operator!=(const S<int>&, const S<int>&); bool operator==(const S<int>&, const S<int>&);
template <class T> struct S { T v; bool operator!=(const S&) const = default; }; using L = S<int>;
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
4:43: error: attempt to use a deleted function
3:41: note: explicitly defaulted function was implicitly deleted here
2:35: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d24_ne_local_none**
```
#include <compare>
int main() { struct L { int v; bool operator!=(const L&) const = default; }; L a{1}; return a != a; }
```
```
2:37: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:37: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:66: note: replace 'default' with 'delete'
2:95: error: object of type 'L' cannot be compared because its 'operator!=' is implicitly deleted
2:37: note: explicitly defaulted function was implicitly deleted here
2:37: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d24_ne_local_ambig**
```
#include <compare>
struct B { int v; }; struct C2 { int w; }; bool operator==(const B&, const B&); bool operator==(const C2&, const C2&);
int main() { struct L : B, C2 { bool operator!=(const L&) const = default; }; L a{{1},{2}}; return a != a; }
```
```
3:38: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:38: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:49: note: candidate function
2:86: note: candidate function
3:67: note: replace 'default' with 'delete'
3:102: error: object of type 'L' cannot be compared because its 'operator!=' is implicitly deleted
3:38: note: explicitly defaulted function was implicitly deleted here
3:38: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:49: note: candidate function
2:86: note: candidate function
```

**w01_friend_ne_member_eq**
```
struct L { int v; bool operator==(const L& o) const { return v == o.v; }
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w02_friend_ne_fwd_eq**
```
struct L; bool operator==(const L&, const L&);
struct L { int v; friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w03_friend_ne_defaulted_member_eq**
```
struct L { int v; bool operator==(const L&) const = default;
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w04_friend_ne_hidden_eq**
```
struct L { int v; friend bool operator==(const L&, const L&) = default;
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w05_friend_lt_member_ss**
```
#include <compare>
struct L { int v; auto operator<=>(const L&) const = default;
  friend bool operator<(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w06_friend_ne_implicit_eq**
```
#include <compare>
struct L { int v; auto operator<=>(const L&) const = default;
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```
