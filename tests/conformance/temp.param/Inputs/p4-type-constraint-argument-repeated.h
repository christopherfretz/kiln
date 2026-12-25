#pragma GCC system_header
template <class T, char N> concept C = true;
// Not instantiated: no error, here in a system header or elsewhere.
template <class Z> C<301> auto in_header(Z z) { return z; }
