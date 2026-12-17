#pragma once
#include <openssl/sha.h>
#include <cassert>
#include <cstring>
// Packet.cpp expects the Arduino SHA256 class instead of the OpenSSL function.
#define SHA256 StockSha256
struct StockSha256 {
    SHA256_CTX ctx;
    StockSha256() { SHA256_Init(&ctx); }
    void update(const void* p, size_t n) { SHA256_Update(&ctx, p, n); }
    void finalize(void* p, size_t n) {
        unsigned char digest[32];
        assert(n <= sizeof(digest));
        SHA256_Final(digest, &ctx);
        memcpy(p, digest, n);
    }
};
