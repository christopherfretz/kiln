struct O { friend O operator<=>(O, int); };
bool f(O a) { return 0 < a; }
