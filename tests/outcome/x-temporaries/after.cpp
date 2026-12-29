struct T { T(int); ~T(); int v; };
int extended() { const T r = T(1); return r.v; }
int statement() { return T(2).v; }
int constant() { static constexpr const int& r = 6; return r; }
int same() { const T& r = T(1); return r.v; }
