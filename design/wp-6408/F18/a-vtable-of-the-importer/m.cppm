export module m;
export int in();
module :private;
struct Z { friend int zz(Z &) { return 1; } };
int in() { return 1; }
