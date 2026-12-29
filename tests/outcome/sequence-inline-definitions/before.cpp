inline bool d(unsigned char c); inline bool l(unsigned char c); inline bool n(unsigned char c);
inline bool d(unsigned char c) { return c < 58; }
inline bool l(unsigned char c) { return c > 64; }
inline bool n(unsigned char c) { return d(c) || l(c); }
bool u(unsigned char c) { return n(c); } bool v(unsigned char c) { return d(c); }
