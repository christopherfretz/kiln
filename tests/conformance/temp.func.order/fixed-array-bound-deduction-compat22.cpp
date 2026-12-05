// WP-4584: deducing the bound before or after T makes the same comparison.
//@ std: c++20
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 19:18 error "call to 'po' is ambiguous"
//@ diag: 16:29 note "candidate function [with T = unsigned char, N = '\\x01']"
//@ diag: 17:24 note "candidate function [with T = unsigned char]"
//@ diag: 25:18 error "call to 'reverse' is ambiguous"
//@ diag: 22:29 note "candidate function [with T = unsigned char, N = '\\x03']"
//@ diag: 23:24 note "candidate function [with T = unsigned char]"
//@ diag: 29:18 error "call to 'pack' is ambiguous"
//@ diag: 27:33 note "candidate function [with T = unsigned char, Ns = <'\\x01', '\\x03'>]"
//@ diag: 28:24 note "candidate function [with U = unsigned char]"

template<class T, T N> char po(int (&)[N], T);
template<class T> long po(int (&)[1], T);
int a1[1];
long r1 = sizeof(po(a1, (unsigned char)0));
int main() {}

template<class T, T N> char reverse(T, int (&)[N]);
template<class T> long reverse(T, int (&)[3]);
int a3[3];
long r3 = sizeof(reverse((unsigned char)0, a3));

template<class T, T... Ns> char pack(T, int (&...args)[Ns]);
template<class U> long pack(U, int (&)[1], int (&)[3]);
long rp = sizeof(pack((unsigned char)0, a1, a3));
