// [class.member.lookup] Two bases supply distinct member templates.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:30 error "member 'V' found in multiple base classes of different types"
//@ diag: 11:35 note "member found by ambiguous name lookup"
//@ diag: 12:35 note "member found by ambiguous name lookup"
//@ diag: 13:48 error "member 'V' found in multiple base classes of different types"
//@ diag: 11:35 note "member found by ambiguous name lookup"
//@ diag: 12:35 note "member found by ambiguous name lookup"

struct L { template<class> struct V { V() {} }; };
struct R { template<class> struct V { V() {} }; };
struct D : L, R { struct X : V<int> {}; struct V<int>* p; };
