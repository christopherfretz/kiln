export module pvfp;
export import :part;

module :private;
struct Hidden { friend int g(Hidden &) { return 1; } int v = 0; } h;
Hidden &hidden() { return h; }
int in_hidden() { return call(h); }
