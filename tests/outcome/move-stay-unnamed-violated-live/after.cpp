namespace app::pkg { namespace { int local() { return 3; } } }
int main() { return app::pkg::local(); }
