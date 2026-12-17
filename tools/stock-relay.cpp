// A stock Mesh base class with a fixed relay policy and inert virtual peripherals.
// This host executable only processes one known ACK. Never link it into firmware.
#include "Mesh.h"
#include "helpers/StaticPoolPacketManager.h"
#include <cstdlib>
#include <cassert>
#include "Packet.h"
#include <cstdio>
#include <cstring>
using namespace mesh;

// No crypto or key material is needed for this ACK. Abort if that changes.
Identity::Identity() : pub_key{} {}
LocalIdentity::LocalIdentity() = default;
void LocalIdentity::calcSharedSecret(uint8_t*, const uint8_t*) const { abort(); }
bool Identity::verify(const uint8_t*, const uint8_t*, int) const { abort(); }
int Utils::MACThenDecrypt(const uint8_t*, uint8_t*, const uint8_t*, int) { abort(); }
int Utils::encryptThenMAC(const uint8_t*, uint8_t*, const uint8_t*, int) { abort(); }
uint32_t RNG::nextInt(uint32_t low, uint32_t) { return low; }

struct Device : Radio, MillisecondClock, RNG, RTCClock, MeshTables {
    bool seen = false;
    unsigned long getMillis() override { return 1; }
    uint32_t getCurrentTime() override { return 1; }
    void setCurrentTime(uint32_t) override {}
    void random(uint8_t*, size_t) override { abort(); }
    int recvRaw(uint8_t*, int) override { abort(); }
    uint32_t getEstAirtimeFor(int) override { return 1; }
    float packetScore(float, int) override { return 1; }
    bool startSendRaw(const uint8_t*, int) override { abort(); }
    bool isSendComplete() override { return true; }
    void onSendFinished() override {}
    bool isInRecvMode() const override { return true; }
    bool wasSeen(const Packet*) override { return seen; }
    void markSeen(const Packet*) override { seen = true; }
    void clear(const Packet*) override { seen = false; }
};

struct Relay : Mesh {
    Relay(Device& d, PacketManager& pool) : Mesh(d,d,d,d,pool,d) {
        self_id.pub_key[0] = 17;
        self_id.pub_key[1] = 29;
    }
    bool allowPacketForward(const Packet*) override { return true; }
    using Mesh::onRecvPacket;
};

int main(int argc, char**) {
    mesh::Packet p;
    uint8_t buf[MAX_TRANS_UNIT]{};
    if (argc == 1) {
        p.header = ROUTE_TYPE_FLOOD | (PAYLOAD_TYPE_ACK << PH_TYPE_SHIFT);
        p.setPathHashSizeAndCount(2, 0);
        p.payload_len = 4;
        p.payload[0] = 42;
        p.payload[1] = p.payload[2] = p.payload[3] = 0;
        const auto size = p.writeTo(buf);
        return fwrite(buf, 1, size, stdout) == size ? 0 : 1;
    }
    // Only the fixed, valid MCRS output from the test below reaches here.
    auto n = fread(buf, 1, sizeof buf, stdin);
    assert(n == 10 && buf[1] == 66 && p.readFrom(buf, n));
    assert(p.isRouteFlood() && p.getPayloadType() == PAYLOAD_TYPE_ACK);
    assert(p.getPathHashCount() == 2 && p.getPathHashSize() == 2);
    assert(p.payload_len == 4 && p.payload[0] == 42);
    uint8_t out[MAX_TRANS_UNIT];
    assert(p.writeTo(out) == n && !memcmp(out, buf, n));
    Device d;
    StaticPoolPacketManager pool(2);
    Relay relay(d, pool);
    assert(relay.onRecvPacket(&p) == ACTION_RETRANSMIT(3));
    assert(p.getPathHashCount() == 3 && p.path[4] == 17 && p.path[5] == 29);
    assert(relay.onRecvPacket(&p) == ACTION_RELEASE);
}
