struct O { friend bool operator<(O, int); friend O operator<=>(O, int); };
struct M {};
O operator<=>(const M&, int);
bool f(M a) { return 0 < a; }
