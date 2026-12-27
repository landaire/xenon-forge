//! What the kernel cannot do, or does only in one way: the driver asks for it,
//! and the crate refuses or arranges it.

mod simulation;

use std::cell::Cell;
use std::cell::RefCell;
use std::num::NonZeroU16;

use simulation::Interface;
use simulation::bulk;
use xbox360_driver::Failure;
use xbox360_driver::usb;
use xbox360_driver::usb::Connection;
use xbox360_driver::usb::Descriptor;
use xbox360_driver::usb::DeviceDescriptor;
use xbox360_driver::usb::EndpointAddress;
use xbox360_driver::usb::In;
use xbox360_driver::usb::Input;
use xbox360_driver::usb::InterfaceDescriptor;
use xbox360_driver::usb::Limits;
use xbox360_driver::usb::Offer;
use xbox360_driver::usb::OpenError;
use xbox360_driver::usb::Reason;
use xbox360_driver::usb::Recipient;
use xbox360_driver::usb::Request;
use xbox360_driver::usb::RequestCode;
use xbox360_driver::usb::RequestKind;
use xbox360_driver::usb::TooLong;
use xbox360_driver::usb::Transfer;
use xbox360_driver::usb::TransferType;

const PACKET: usize = 64;
/// The most that a request can move.
const REQUEST: usize = 0x4000;

const ADAPTER: Interface = Interface {
    class: 10,
    protocol: 0,
    endpoints: &[bulk(0x81, PACKET as u16)],
};
const GET_DESCRIPTOR: Request = Request {
    kind: RequestKind::Standard,
    recipient: Recipient::Device,
    code: RequestCode::GET_DESCRIPTOR,
    value: 0x0200,
    index: 0,
};

struct Adapter;

struct Device {
    input: Input<Adapter>,
}

thread_local! {
    static REFUSES: Cell<bool> = const { Cell::new(false) };
    /// The endpoint of a refused device, which the driver does not drop.
    static KEPT: RefCell<Option<Input<Adapter>>> = const { RefCell::new(None) };
    static COMPLETED: Cell<usize> = const { Cell::new(0) };
    static DROPPED: Cell<usize> = const { Cell::new(0) };
}

impl Drop for Device {
    fn drop(&mut self) {
        DROPPED.set(DROPPED.get() + 1);
    }
}

impl usb::Driver for Adapter {
    const LIMITS: Limits = Limits {
        devices: 1,
        endpoints: 1,
        transfers: 2,
        // The second buffer does not start at the begin of a page.
        transfer_size: 0x5004,
        timers: 0,
        control: true,
    };

    type Device = Device;

    fn load() -> Result<Self, Failure> {
        Ok(Self)
    }

    fn supports(
        &mut self,
        _device: &DeviceDescriptor,
        interface: Option<&InterfaceDescriptor>,
    ) -> bool {
        interface.is_some()
    }

    fn add(&mut self, offer: Offer<'_, Self>) {
        let descriptor = offer.endpoint::<In>(TransferType::Bulk, 0).unwrap();
        let input = offer.open(descriptor).unwrap();
        let (first, second) = (offer.transfer().unwrap(), offer.transfer().unwrap());
        check_not_run(&first);

        if REFUSES.get() {
            input.read(first);
            KEPT.set(Some(input));
            return;
        }

        assert_eq!(
            offer.open(descriptor).unwrap_err(),
            OpenError::NoFreeEndpoint { limit: 1 }
        );
        let device = offer.accept(Device { input });
        check_types(&device);
        check_requests(&device, first, second);
    }

    fn completed(
        &mut self,
        device: &mut Connection<'_, Self>,
        transfer: Transfer<Self>,
        result: Result<(), Failure>,
    ) {
        COMPLETED.set(COMPLETED.get() + 1);
        assert_eq!(result, Ok(()));

        if transfer.endpoint() == Some(EndpointAddress::DEFAULT) {
            assert_eq!(transfer.request(), Some(RequestCode::GET_DESCRIPTOR));
            assert_eq!(transfer.data().len(), REQUEST);
            // What a run left is gone when the transfer is taken again.
            drop(transfer);
            let transfer = device.transfer().unwrap();
            check_not_run(&transfer);
            device.input.read_packet(transfer);
        } else {
            assert_eq!(transfer.endpoint(), Some(EndpointAddress::new(0x81)));
            assert_eq!(transfer.request(), None);
            assert_eq!(transfer.data().len(), PACKET);
        }
    }
}

usb::driver!(Adapter);
xbox360_driver::module!(Adapter);

fn check_not_run(transfer: &Transfer<Adapter>) {
    assert_eq!(transfer.endpoint(), None);
    assert_eq!(transfer.request(), None);
    assert!(transfer.data().is_empty());
}

/// Endpoints for control and isochronous transfers are not opened, whatever a
/// device writes into its configuration.
fn check_types(device: &Connection<'_, Adapter>) {
    for attributes in [0, 1] {
        let bytes = [7, 5, 0x81, attributes, 8, 0, 1];
        let Some(Descriptor::Endpoint(endpoint)) = usb::descriptors(&bytes).next() else {
            panic!("not an endpoint");
        };
        assert_eq!(endpoint.transfer_type(), None);

        let descriptor = endpoint.direction::<In>().unwrap();
        assert_eq!(
            device.open(descriptor).unwrap_err(),
            OpenError::TransferType { attributes }
        );
    }
}

fn check_requests(
    device: &Connection<'_, Adapter>,
    first: Transfer<Adapter>,
    mut second: Transfer<Adapter>,
) {
    let too_long = Reason::TooLong(TooLong {
        length: REQUEST + 1,
        capacity: REQUEST,
    });

    let length = NonZeroU16::new(REQUEST as u16 + 1).unwrap();
    let refused = device.request_data(first, GET_DESCRIPTOR, length);
    assert_eq!(refused.unwrap_err().reason, too_long);

    second.fill(&[0; REQUEST + 1]).unwrap();
    let refused = device.request(second, GET_DESCRIPTOR).unwrap_err();
    assert_eq!(refused.reason, too_long);

    let length = NonZeroU16::new(REQUEST as u16).unwrap();
    device
        .request_data(refused.transfer, GET_DESCRIPTOR, length)
        .unwrap();
}

#[test]
fn what_the_kernel_cannot_do() {
    simulation::load(__driver_module_enter, 1);

    simulation::plug_in(0, &[ADAPTER]);
    simulation::succeed(0, REQUEST);
    // The controller moved a packet and counts more, whose bytes nobody wrote.
    simulation::succeed_with_wrong_count(0, PACKET, 4 * PACKET);
    assert_eq!(COMPLETED.get(), 2);
    simulation::finish();
    assert_eq!(DROPPED.get(), 1);

    // The kernel would free a refused device while the endpoint closes. So it
    // stays, without function, and takes the only place.
    REFUSES.set(true);
    simulation::plug_in(0, &[ADAPTER]);
    assert!(simulation::is_plugged(0));
    simulation::plug_in(1, &[ADAPTER]);
    assert!(!simulation::is_plugged(1));
    simulation::end_all_closes();
    assert_eq!(simulation::running(), 0);
    simulation::finish();
    KEPT.take();
    assert_eq!((COMPLETED.get(), DROPPED.get()), (2, 1));

    REFUSES.set(false);
    simulation::plug_in(0, &[ADAPTER]);
    assert!(simulation::is_plugged(0));
    simulation::finish();
}
