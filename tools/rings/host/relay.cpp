// Host-only synthetic group floods. One process owns the stock packet pools
// for one trial, then exits. Never use this fixture on arbitrary radio input.
#include "Mesh.h"
#include "helpers/StaticPoolPacketManager.h"
#include "helpers/SimpleMeshTables.h"
#include <cassert>
#include <cstdlib>
#include <cstring>
#include <random>
using namespace mesh;

// No channel keys. Fail closed if this fixture reaches a cryptographic operation.
Identity::Identity() : pub_key{} {}
LocalIdentity::LocalIdentity() = default;
void LocalIdentity::calcSharedSecret(uint8_t*, const uint8_t*) const { abort(); }
void LocalIdentity::sign(uint8_t*, const uint8_t*, int) const { abort(); }
bool Identity::verify(const uint8_t*, const uint8_t*, int) const { abort(); }
int Utils::MACThenDecrypt(const uint8_t*, uint8_t*, const uint8_t*, int) { abort(); }
int Utils::encryptThenMAC(const uint8_t*, uint8_t*, const uint8_t*, int) { abort(); }
uint32_t RNG::nextInt(uint32_t low, uint32_t high) {
    uint32_t value;
    random(reinterpret_cast<uint8_t*>(&value), sizeof value);
    return low + value % (high - low);
}

struct Device : Radio, MillisecondClock, RNG, RTCClock {
    unsigned long now = 0;
    std::mt19937 gen;
    const uint32_t* times;
    const uint8_t* in;
    uint8_t* out;
    int len, tx;
    bool busy;
    unsigned long getMillis() override { return now; }
    uint32_t getCurrentTime() override { return now / 1000; }
    void setCurrentTime(uint32_t) override {}
    void random(uint8_t* p, size_t n) override {
        assert(n == 4);
        uint32_t x = gen();
        memcpy(p, &x, 4);
    }
    int recvRaw(uint8_t* p, int n) override {
        assert(n >= len && len >= 0);
        if (len) memcpy(p, in, len);
        return len;
    }
    uint32_t getEstAirtimeFor(int n) override {
        assert(n >= 0 && n <= 256);
        return times[n];
    }
    float packetScore(float, int) override { return 1; }
    bool startSendRaw(const uint8_t* p, int n) override {
        assert(n > 0 && n <= 256);
        memcpy(out, p, n);
        tx = n;
        return true;
    }
    // Rust advances virtual time through the whole TX before calling loop again.
    bool isSendComplete() override { return true; }
    void onSendFinished() override {}
    bool isInRecvMode() const override { return true; }
    bool isReceiving() override { return busy; }
};
struct Relay : Mesh {
    int hop_limit = std::getenv("MCRS_STOCK_HOPS") ? std::atoi(std::getenv("MCRS_STOCK_HOPS")) : 64;
    Relay(Device& d, PacketManager& m, MeshTables& t) : Mesh(d,d,d,d,m,t) {}
    bool allowPacketForward(const Packet* p) override { return p->getPathHashCount() < hop_limit; }
    int calcRxDelay(float, uint32_t) const override { return 0; }
    uint32_t getRetransmitDelay(const Packet* p) override {
        auto ms = _radio->getEstAirtimeFor(2 + p->getPathByteLen() + p->payload_len);
        return getRNG()->nextInt(0, 5 * (ms / 2) + 1);
    }
};
struct Node {
    Device d;
    StaticPoolPacketManager pool{32};
    SimpleMeshTables table;
    Relay r{d,pool,table};
};
extern "C" Node* init_relay(uint32_t seed, const uint8_t* key) {
    auto n = new Node{};
    n->d.gen.seed(seed);
    memcpy(n->r.self_id.pub_key, key, 32);
    n->r.begin();
    return n;
}
extern "C" int step(Node* n, uint64_t now, const uint32_t* times, const uint8_t* in,
                    int len, uint8_t* out, int busy, int* q) {
    auto& d = n->d;
    d.now = now;
    d.times = times;
    d.in = in;
    d.len = len;
    d.out = out;
    d.tx = 0;
    d.busy = busy;
    n->r.loop();
    *q = n->pool.getOutboundTotal();
    return d.tx;
}
