//@ expect: compile-fail
//@ strict-diags
//@ diag: 9:38 error "concept cannot have associated constraints"
//@ diag: 10:27 error "concept cannot have associated constraints"
//@ diag: 11:28 error "concept cannot have associated constraints"
//@ diag: 12:41 error "concept cannot have associated constraints"
// [temp.concept]/4, [temp.constr.decl]/3 (WP-3984).
template<class T> concept P = true;
template<class T, P U = int> concept A13 = true;
template<P... Ts> concept Pack = true;
template<P auto I> concept Value = true;
template<class T> requires P<T> concept Head = true;
