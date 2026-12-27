// [class.friend]/1, Itanium C++ ABI 2.2 "POD for the purpose of layout": an
// `operator=` of another class that takes the befriending class as its
// parameter is no copy assignment operator of that class. P stays a POD for
// layout, so neither a derived class nor a [[no_unique_address]] member
// places anything in its tail padding (WP-5993: kiln did, both sizes were 8).
// The other target is befriended-assignment-tail-padding-aarch64.cpp.
//@ expect: compile-ok
//@ strict-diags
//@ args: --target=x86_64-linux-gnu
struct P;
struct C { C& operator=(const P&); };
struct P { friend C& C::operator=(const P&); int i; char c; };
struct D : P { char d; };
struct N { [[no_unique_address]] P p; char d; };
static_assert(sizeof(P) == 8);
static_assert(sizeof(D) == 12);
static_assert(sizeof(N) == 12);

// A class with a copy assignment operator of its own is no POD for layout,
// whatever it befriends.
struct OwnP;
struct OwnC { OwnC& operator=(const OwnP&); };
struct OwnP { friend OwnC& OwnC::operator=(const OwnP&); OwnP& operator=(const OwnP&); int i; char c; };
struct OwnD : OwnP { char d; };
struct OwnN { [[no_unique_address]] OwnP p; char d; };
static_assert(sizeof(OwnP) == 8);
static_assert(sizeof(OwnD) == 8);
static_assert(sizeof(OwnN) == 8);
