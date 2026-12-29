struct Box { Box(int); Box(long); int v; };
Box make() { return Box(1); }
Box list() { return Box{1}; }
int same() { return 1; }
