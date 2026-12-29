struct Box { Box(int); Box(long); int v; };
Box make() { return Box(1L); }
Box list() { return Box{1L}; }
int same() { return 1; }
