// [class.compare.secondary]/2: a defaulted secondary comparison is deleted
// when the expression its rewritten candidate gives is not usable, so a
// concept, a requires-expression and a declaration's decltype only see that
// it cannot be used. Each class is asked once.
#include "../../cmp.categories/Inputs/compare.h"

#define QUESTIONS(TAG, OP)                                                     \
  template <class T> concept c_##TAG = requires(const T& a) { a OP a; };       \
  template <class T> constexpr int r_##TAG() {                                 \
    if constexpr (requires(const T& a) { a OP a; }) return 7; else return 50;  \
  }                                                                            \
  template <class T> auto f_##TAG(const T& a, int) -> decltype(a OP a, 1);     \
  template <class T> char f_##TAG(const T&, long);
QUESTIONS(ne, !=)
QUESTIONS(lt, <)
QUESTIONS(le, <=)
QUESTIONS(gt, >)
QUESTIONS(ge, >=)

struct X {};
struct Deleted {};
bool operator<(Deleted, int) = delete;
bool operator<=(Deleted, int) = delete;
bool operator>(Deleted, int) = delete;
bool operator>=(Deleted, int) = delete;
struct Explicit { explicit operator bool() const; };
struct NotBool {};
Explicit operator<(NotBool, int);
Explicit operator<=(NotBool, int);
Explicit operator>(NotBool, int);
Explicit operator>=(NotBool, int);
template <class T> struct From { From(const T&); };

// The primary operator of class N.
#define CLASS(N, P) X operator P(const N&, const N&);
#define VOID(N, P) void operator P(const N&, const N&);
#define DELETED(N, P) Deleted operator P(const N&, const N&);
#define NOT_BOOL(N, P) NotBool operator P(const N&, const N&);
#define OWN_REVERSED_EQ(N, P) bool operator P(const N&, From<N>);
#define OWN_REVERSED(N, P) std::strong_ordering operator P(const N&, From<N>);

// Three classes of each place of the default, one for each question.
#define CONCEPT(TAG, ...) static_assert(!c_##TAG<__VA_ARGS__>);
#define REQUIRES(TAG, ...) static_assert(r_##TAG<__VA_ARGS__>() == 50);
#define DECLTYPE(TAG, ...) static_assert(sizeof(f_##TAG(*(const __VA_ARGS__*)nullptr, 0)) == 1);
#define MEMBER(N, PRIMARY, P, OP)                                              \
  struct N; PRIMARY(N, P)                                                      \
  struct N { bool operator OP(const N&) const = default; };
#define FRIEND(N, PRIMARY, P, OP)                                              \
  struct N; PRIMARY(N, P)                                                      \
  struct N { friend bool operator OP(const N&, const N&) = default; };
#define TEMPLATE_MEMBER(N, PRIMARY, P, OP)                                     \
  template <class T> struct N; PRIMARY(N<int>, P)                              \
  template <class T> struct N { bool operator OP(const N&) const = default; };
#define TEMPLATE_FRIEND(N, PRIMARY, P, OP)                                     \
  template <class T> struct N; PRIMARY(N<int>, P)                              \
  template <class T> struct N { friend bool operator OP(const N&, const N&) = default; };
#define ASK(NAME, PRIMARY, P, OP, TAG)                                         \
  namespace NAME##_##TAG {                                                     \
  MEMBER(M1, PRIMARY, P, OP) CONCEPT(TAG, M1)                                  \
  MEMBER(M2, PRIMARY, P, OP) REQUIRES(TAG, M2)                                 \
  MEMBER(M3, PRIMARY, P, OP) DECLTYPE(TAG, M3)                                 \
  FRIEND(F1, PRIMARY, P, OP) CONCEPT(TAG, F1)                                  \
  FRIEND(F2, PRIMARY, P, OP) REQUIRES(TAG, F2)                                 \
  FRIEND(F3, PRIMARY, P, OP) DECLTYPE(TAG, F3)                                 \
  TEMPLATE_MEMBER(T1, PRIMARY, P, OP) CONCEPT(TAG, T1<int>)                    \
  TEMPLATE_MEMBER(T2, PRIMARY, P, OP) REQUIRES(TAG, T2<int>)                   \
  TEMPLATE_MEMBER(T3, PRIMARY, P, OP) DECLTYPE(TAG, T3<int>)                   \
  TEMPLATE_FRIEND(G1, PRIMARY, P, OP) CONCEPT(TAG, G1<int>)                    \
  TEMPLATE_FRIEND(G2, PRIMARY, P, OP) REQUIRES(TAG, G2<int>)                   \
  TEMPLATE_FRIEND(G3, PRIMARY, P, OP) DECLTYPE(TAG, G3<int>)                   \
  struct Base; PRIMARY(Base, P) struct Base {};                                \
  inline void local() {                                                        \
    struct L1 : Base { bool operator OP(const L1&) const = default; };         \
    struct L2 : Base { bool operator OP(const L2&) const = default; };         \
    struct L3 : Base { bool operator OP(const L3&) const = default; };         \
    CONCEPT(TAG, L1) REQUIRES(TAG, L2) DECLTYPE(TAG, L3)                       \
  }                                                                            \
  }
// The primary operator is a member.
#define ASK_MEMBER_PRIMARY(NAME, TYPE, P, OP, TAG)                             \
  namespace NAME##_##TAG {                                                     \
  struct M1 { TYPE operator P(const M1&) const; bool operator OP(const M1&) const = default; };             \
  struct F1 { TYPE operator P(const F1&) const; friend bool operator OP(const F1&, const F1&) = default; }; \
  template <class T> struct T1 { TYPE operator P(const T1&) const; bool operator OP(const T1&) const = default; };             \
  template <class T> struct G1 { TYPE operator P(const G1&) const; friend bool operator OP(const G1&, const G1&) = default; }; \
  CONCEPT(TAG, M1) REQUIRES(TAG, F1) DECLTYPE(TAG, T1<int>) CONCEPT(TAG, G1<int>)                                              \
  }

ASK(class_result, CLASS, ==, !=, ne)
ASK(void_result, VOID, ==, !=, ne)
ASK(own_reversed, OWN_REVERSED_EQ, ==, !=, ne)
ASK_MEMBER_PRIMARY(class_member, X, ==, !=, ne)
ASK_MEMBER_PRIMARY(void_member, void, ==, !=, ne)
#define RELATIONAL(OP, TAG)                                                    \
  ASK(class_result, CLASS, <=>, OP, TAG)                                       \
  ASK(void_result, VOID, <=>, OP, TAG)                                         \
  ASK(deleted_result, DELETED, <=>, OP, TAG)                                   \
  ASK(not_bool, NOT_BOOL, <=>, OP, TAG)                                        \
  ASK(own_reversed, OWN_REVERSED, <=>, OP, TAG)                                \
  ASK_MEMBER_PRIMARY(class_member, X, <=>, OP, TAG)                            \
  ASK_MEMBER_PRIMARY(void_member, void, <=>, OP, TAG)                          \
  ASK_MEMBER_PRIMARY(deleted_member, Deleted, <=>, OP, TAG)
RELATIONAL(<, lt)
RELATIONAL(<=, le)
RELATIONAL(>, gt)
RELATIONAL(>=, ge)
