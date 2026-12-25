export module fne:part;
export struct PE;
int pg(PE);
export struct PE { friend int pg(PE); };
int pg(PE) { return 1; }
