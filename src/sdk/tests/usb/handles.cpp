/*
 * A driver that does with its offers, endpoints and transfers whatever the
 * types let it do, in every order of the kernel's calls (simulation.c).
 */

#include "simulation.h"

#include <xbox360/driver/usb.hpp>

namespace usb = xbox360::usb;
using xbox360::Move;

namespace {

int Live; /* the devices that are not destroyed yet */

class Handles {
public:
    /* What SimulationChoose returns to Add, and to Completed. */
    static constexpr unsigned kRefuseAndKeep = 3;
    static constexpr unsigned kClose = 2;
    static constexpr unsigned kReadAll = 8;
    static constexpr usb::Limits kLimits = {
        .Devices = DEVICES, .Endpoints = 2, .Transfers = 2, .TransferSize = 8, .Control = true};

    struct Device {
        usb::Input<Handles> Input;
        usb::Output<Handles> Output;
        USB_ENDPOINT_DESCRIPTOR Descriptor; /* to open the endpoint again */
        bool Counted = (Live++, true);

        ~Device() { Live--; }
    };

    /* What the driver keeps over the removal of a device. */
    struct Kept {
        usb::Transfer<Handles> Transfers[2];
        usb::Input<Handles> Input;
        usb::Output<Handles> Output;
    };
    static Kept Keeps;

    NTSTATUS Load(HANDLE Module) {
        if (Module != SIMULATION_MODULE) {
            SimulationFail("the driver gets the handle of another module");
        }
        return STATUS_SUCCESS;
    }

    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &Interface) {
        return Interface && Interface.Class() == usb::ClassCode::Hid &&
               Interface.Protocol() != usb::ProtocolCode::Keyboard;
    }

    void Add(usb::Offer<Handles> &Offer) {
        auto InputDescriptor = Offer.FindEndpoint<usb::In>(usb::TransferType::Interrupt);
        auto OutputDescriptor = Offer.FindEndpoint<usb::Out>(usb::TransferType::Interrupt);
        NTSTATUS Status;

        if (!InputDescriptor || !OutputDescriptor) {
            return;
        }
        USB_ENDPOINT_DESCRIPTOR Saved = *InputDescriptor;

        /* A place that an earlier device still uses a part of is not free. */
        {
            usb::Transfer<Handles> First = Offer.TakeTransfer();
            usb::Transfer<Handles> Second = Offer.TakeTransfer();

            if (!First || !Second) {
                SimulationFail("an offer without all its transfers");
            }
            if (First.Address() != usb::EndpointAddress::None || First.Length() != 0 ||
                First.WasRequest(usb::RequestCode::ClearFeature)) {
                SimulationFail("a new transfer has something of an earlier run");
            }
        }
        CheckRefusals(Offer, Saved);

        switch (SimulationChoose(6)) {
        case 0: { /* reads and accepts */
            usb::Input<Handles> Input = Offer.Open(InputDescriptor, Status);
            usb::Output<Handles> Output = Offer.Open(OutputDescriptor, Status);

            if (Status == STATUS_INSUFFICIENT_RESOURCES) {
                SimulationFail("an offer without all its endpoints");
            }
            Input.ReadPacket(Offer.TakeTransfer());
            Offer.Accept(Move(Input), Move(Output), Saved);
            break;
        }
        case 1: /* refuses at once */
            break;
        case 2: { /* refuses while a read runs */
            usb::Input<Handles> Input = Offer.Open(InputDescriptor, Status);

            Input.Read(Offer.TakeTransfer());
            break;
        }
        case kRefuseAndKeep: /* refuses, but keeps the endpoint and a transfer */
            Keeps.Input = Offer.Open(InputDescriptor, Status);
            Keeps.Transfers[0] = Offer.TakeTransfer();
            break;
        case 4: { /* accepts without an endpoint, and asks the device something */
            usb::Connection<Handles> &Device = Offer.Accept();

            Device->Descriptor = Saved;
            if (Device.ControlIn(Device.TakeTransfer(), kGetDescriptor, 8) !=
                usb::Outcome::Started) {
                SimulationFail("a request was not sent");
            }
            break;
        }
        default: { /* accepts twice and keeps the endpoint, which only the removal closes */
            usb::Input<Handles> Input = Offer.Open(InputDescriptor, Status);

            Input.Read(Offer.TakeTransfer());
            Keeps.Input = Move(Input);
            Offer.Accept();
            Offer.Accept()->Descriptor = Saved;
            break;
        }
        }
    }

    void Completed(usb::Connection<Handles> &Device, usb::Transfer<Handles> Transfer,
                   NTSTATUS Status) {
        using usb::Outcome;
        usb::Transfer<Handles> Empty;

        if (Live == 0) {
            SimulationFail("a transfer ended without its device");
        }
        if (Transfer.Length() > Transfer.Capacity()) {
            SimulationFail("a transfer with more data than it asked for");
        }
        /* The simulation cancels with a byte at most. */
        if (Status == STATUS_CANCELLED && Transfer.Length() > 1) {
            SimulationFail("a cancelled transfer has the data of the last one");
        }
        switch (SimulationChoose(10)) {
        case 0: /* reads on, after an error too */
            if (!NT_SUCCESS(Status)) {
                Device->Input.Reset();
            }
            Device->Input.ReadPacket(Move(Transfer));
            break;
        case 1: /* frees the transfer, and uses empty handles */
            Empty = Move(Transfer);
            Device->Input.Read(Move(Transfer));
            if (Transfer || Device->Output.Write(Move(Transfer)) != Outcome::Empty ||
                Device.ControlOut(Move(Transfer), kClearFeature) != Outcome::Empty) {
                SimulationFail("an empty transfer ran");
            }
            if (Transfer.Data() != nullptr || Transfer.Length() != 0 || Transfer.Capacity() != 0 ||
                Transfer.SetLength(0) || Transfer.Address() != usb::EndpointAddress::None ||
                Transfer.WasRequest(usb::RequestCode::ClearFeature) ||
                usb::Input<Handles>().Address() != usb::EndpointAddress::None) {
                SimulationFail("an empty handle has something");
            }
            break;
        case kClose:
            Device->Input = {};
            Device->Output = {};
            break;
        case 3:
            Keeps.Transfers[1] = Move(Transfer);
            break;
        case 4:
            if (Transfer.SetLength(9) || !Transfer.SetLength(3)) {
                SimulationFail("a wrong length");
            }
            if ((Device->Output.Write(Move(Transfer)) == Outcome::Started) ==
                static_cast<bool>(Transfer)) {
                SimulationFail("a transfer was started and kept, or neither");
            }
            break;
        case 5:
            if (!Transfer.SetLength(0) ||
                Device.ControlOut(Move(Transfer), kClearFeature) != Outcome::Started) {
                SimulationFail("a request was not sent");
            }
            break;
        case 6: /* keeps the endpoints over the removal */
            Keeps.Input = Move(Device->Input);
            Keeps.Output = Move(Device->Output);
            break;
        case 7: /* uses what it kept, also of a device that is gone */
            Keeps.Input.Read(Move(Keeps.Transfers[0]));
            Keeps.Input.Read(Move(Keeps.Transfers[1]));
            if (Transfer.SetLength(1)) {
                (void)Keeps.Output.Write(Move(Transfer));
            }
            break;
        case kReadAll: /* with all transfers at a time; one that runs is not free */
            Device->Input.Read(Move(Transfer));
            Device->Input.Read(Device.TakeTransfer());
            Device->Input.Read(Device.TakeTransfer());
            break;
        default: /* closes the endpoint and opens it again, which may have to wait */
            Device->Input = {};
            Device->Input = Device.Open(
                usb::EndpointDescriptor<usb::In>(&Device->Descriptor), Status);
            Device->Input.Read(Move(Transfer));
            break;
        }
    }

private:
    /* What Open refuses before the kernel sees it. */
    static void CheckRefusals(usb::Offer<Handles> &Offer, USB_ENDPOINT_DESCRIPTOR Descriptor) {
        NTSTATUS Status = STATUS_SUCCESS;

        if (Offer.Open(usb::EndpointDescriptor<usb::In>(nullptr), Status) ||
            Status != STATUS_INVALID_PARAMETER) {
            SimulationFail("an endpoint without a descriptor was opened");
        }
        for (UCHAR Type = 0; Type < 2; Type++) {
            Status = STATUS_SUCCESS;
            Descriptor.bmAttributes = Type;
            if (Offer.Open(usb::EndpointDescriptor<usb::In>(&Descriptor), Status) ||
                Status != STATUS_INVALID_PARAMETER) {
                SimulationFail("an endpoint for other transfers was opened");
            }
        }
    }

    static constexpr usb::Request kGetDescriptor = {
        usb::Request::Type::Standard, usb::Request::Recipient::Device,
        usb::RequestCode::GetDescriptor, 0x0200, 0};
    static constexpr usb::Request kClearFeature = {
        usb::Request::Type::Standard, usb::Request::Recipient::Endpoint,
        usb::RequestCode::ClearFeature, 0, 0x81};
};

Handles::Kept Handles::Keeps;

} // namespace

/*
 * The endpoint of a refused device closes also when the driver keeps it. The
 * place of the device is not used again while the driver has a handle of it, be
 * that the endpoint or a transfer.
 */
void SimulationCases() {
    for (int Case = 0; Case < 2; Case++) {
        SimulationChooseNext(Handles::kRefuseAndKeep);
        SimulationPlugIn();
        if (!Handles::Keeps.Input || !Handles::Keeps.Transfers[0]) {
            SimulationFail("the driver keeps nothing");
        }
        SimulationEndCloses();
        if (SimulationEndpoints() != 0) {
            SimulationFail("the endpoint of a refused device stays open");
        }
        SimulationFinish();

        if (Case == 0) {
            Handles::Keeps.Transfers[0] = {};
        } else {
            Handles::Keeps.Input = {};
        }
        SimulationCheckRoom(DEVICES - 1);
        SimulationReset();
    }

    /* A read is cancelled whose transfer had data before: Completed looks at its length. */
    SimulationPlugIn();
    SimulationChooseNext(Handles::kReadAll);
    SimulationEndTransfer(0, 8);
    SimulationChooseNext(Handles::kClose);
    SimulationEndTransfer(1, 8);
    SimulationEndCloses();
    SimulationFinish();
    SimulationReset();
}

void SimulationReset() {
    Handles::Keeps = {};
    if (Live != 0) {
        SimulationFail("a device was not destroyed");
    }
}

XBOX360_USB_DRIVER(Handles);
XBOX360_MODULE(Handles);
