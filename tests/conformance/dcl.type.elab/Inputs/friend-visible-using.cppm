export module m;
export namespace N { struct S {}; }
export namespace a { using N::S; typedef N::S S; }
namespace d { using N::S; export using a::S; }
