// call has a deduced return type: the importer instantiates it at its use, not at its end.
import m;
int main() { return in() == 1 && call(mk()) == 1 ? 0 : 1; }
