struct Bits { unsigned b : 32; };
void use(Bits& s) { s.b >>= 1; }
