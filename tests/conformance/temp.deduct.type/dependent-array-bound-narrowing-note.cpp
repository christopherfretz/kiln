// WP-4562: the substitution note names the actual bound and substituted type.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 10:15 error "no matching function for call to 'candidate'"
//@ diag: 8:29 note "candidate template ignored: substitution failure [with T = unsigned char]: non-type template argument evaluates to 300, which cannot be narrowed to type 'unsigned char'"

template<class T, T N> void candidate(int (&)[N], T);
int large[300];
void call() { candidate(large, static_cast<unsigned char>(0)); }
