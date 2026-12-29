struct Bits { unsigned b : 3; };
void use(Bits& s) { s.b >>= 1; }
